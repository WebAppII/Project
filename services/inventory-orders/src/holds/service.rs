//! Use cases for reserving seats and reading holds (L06, L15).

use chrono::Duration;

use super::ports::{HoldReader, HoldTransaction, HoldTransactions};
use crate::domain::{
    CustomerId, Hold, HoldId, HoldItem, HoldState, Money, RequestKey, SeatId, SessionId,
};
use crate::service::{ServiceError, corrupt};

/// Loads the customer's hold in its current state (L15).
pub(crate) async fn get_customer_hold(
    holds: &impl HoldReader,
    hold: HoldId,
    customer: &CustomerId,
) -> Result<Option<Hold>, ServiceError> {
    holds.find_hold(hold, customer).await
}

/// Reserves the requested seats for ten minutes.
/// An identical retry within the 24-hour replay window returns the original hold (L11).
pub(crate) async fn place_hold(
    holds: &impl HoldTransactions,
    session: &SessionId,
    customer: &CustomerId,
    key: &RequestKey,
    mut requested: Vec<SeatId>,
) -> Result<Hold, ServiceError> {
    requested.sort();
    if !(1..=10).contains(&requested.len()) || requested.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(ServiceError::InvalidSeatSelection);
    }
    let mut tx = holds.begin_hold().await?;
    if !tx.try_lock_request(session, customer, key).await? {
        return Err(ServiceError::HoldInProgress);
    }

    let config = tx
        .load_session_configuration(session)
        .await?
        .ok_or(ServiceError::InventoryNotFound)?;
    if let Some((seats, previous)) = tx.find_previous_hold(session, customer, key).await? {
        if seats != requested {
            return Err(ServiceError::HoldKeyReused);
        }
        tx.commit().await?;
        return Ok(previous);
    }
    tx.lock_basket(session, customer, &requested).await?;
    let now = tx.current_time().await?;
    if now < config.sales_open_at || now >= config.sales_close_at {
        return Err(ServiceError::SalesClosed);
    }
    if tx.any_seat_claimed(session, &requested, now).await? {
        return Err(ServiceError::SeatAlreadyReserved);
    }
    let count = tx.active_hold_seat_count(session, customer, now).await?;
    if count + requested.len() as i64 > 10 {
        return Err(ServiceError::CustomerHoldLimitExceeded);
    }
    let mut total = Money::eur(0);
    let mut items = Vec::new();
    for seat_id in &requested {
        let seat = config
            .seats
            .iter()
            .find(|seat| seat.seat_id == seat_id.as_str())
            .ok_or(ServiceError::SeatNotFound)?;
        let unit_price = seat
            .unit_price
            .to_money()
            .ok_or_else(|| corrupt("seat price"))?;
        total = total
            .checked_add(unit_price)
            .ok_or_else(|| corrupt("hold total"))?;
        items.push(HoldItem {
            seat_id: seat_id.clone(),
            price_tier_id: seat.price_tier_id.clone(),
            unit_price,
        });
    }
    let expiry = now + Duration::seconds(600);
    let hold_id = tx
        .insert_hold(session, customer, key, expiry, &requested)
        .await?;
    tx.reserve_seats_for_hold(session, &requested, hold_id, now, expiry)
        .await?;
    let hold = Hold {
        hold_id,
        session_id: session.clone(),
        customer_id: customer.clone(),
        items,
        total,
        state: HoldState::Active,
        created_at: now,
        expires_at: expiry,
        version: HoldState::Active.version(),
    };
    tx.save_hold(&hold).await?;
    tx.save_hold_idempotency(session, customer, key, hold_id, now)
        .await?;
    tx.commit().await?;
    // Emit only for a committed creation, never for a replay (L11, L25).
    tracing::info!(event = "hold_created", hold_id = %hold.hold_id, "Creation committed");
    Ok(hold)
}
