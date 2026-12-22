//! Use cases for reserving seats and reading holds (L06, L15).

use chrono::{DateTime, Duration, Utc};

use super::ports::{HoldReader, HoldReleaser, HoldTransaction, HoldTransactions};
use crate::domain::{
    CustomerId, Hold, HoldId, HoldItem, HoldState, Money, ReadScope, RequestKey, SeatId, SessionId,
};
use crate::inventory::SessionInventory;
use crate::service::{ServiceError, corrupt};

// -----------------------------------------------------------------------------
// Reservation limits
// -----------------------------------------------------------------------------

const MAX_SEATS_PER_HOLD: usize = 10;
const MAX_ACTIVE_SEATS_PER_CUSTOMER: i64 = 10;
const HOLD_TTL_SECONDS: i64 = 600;

// -----------------------------------------------------------------------------
// Hold lookup (L15)
// -----------------------------------------------------------------------------

/// Loads the current hold within the caller's read scope (L15, L24).
pub(crate) async fn get_visible_hold(
    holds: &impl HoldReader,
    hold: HoldId,
    scope: &ReadScope,
) -> Result<Option<Hold>, ServiceError> {
    holds.find_hold(hold, scope).await
}

// -----------------------------------------------------------------------------
// Hold creation (L15, L19)
// -----------------------------------------------------------------------------

/// Reserves the requested seats for ten minutes.
/// An identical retry within the 24-hour replay window returns the original hold (L11).
pub(crate) async fn place_hold(
    holds: &impl HoldTransactions,
    session: &SessionId,
    customer: &CustomerId,
    key: &RequestKey,
    mut requested: Vec<SeatId>,
) -> Result<Hold, ServiceError> {
    validate_seat_selection(&mut requested)?;

    // Serialize attempts with the same key before checking for a replay (L11, L19).
    // Never wait on Redis while holding a database lock (L19, L29).
    let contended = holds.contention_hint(session, &requested).await;
    let mut tx = holds.begin_hold().await?;
    if !tx.try_lock_request(session, customer, key).await? {
        return Err(ServiceError::HoldInProgress);
    }

    let config = tx
        .load_session_configuration(session)
        .await?
        .ok_or(ServiceError::InventoryNotFound)?;

    // Return the original response without reserving the seats again (L11).
    if let Some((seats, previous)) = tx.find_previous_hold(session, customer, key).await? {
        if seats != requested {
            return Err(ServiceError::HoldKeyReused);
        }
        tx.commit().await?;
        return Ok(previous);
    }

    // Preserve replay and sales-window precedence. A miss still takes the locks.
    if contended {
        let now = tx.current_time().await?;
        if now >= config.sales_open_at
            && now < config.sales_close_at
            && tx.any_seat_claimed(session, &requested, now).await?
        {
            return Err(ServiceError::SeatAlreadyReserved);
        }
    }
    tx.lock_basket(session, customer, &requested).await?;

    // Read database time after waiting for locks so expiry checks use a fresh timestamp.
    let now = tx.current_time().await?;
    check_availability(&mut tx, &config, session, customer, &requested, now).await?;
    let (items, total) = build_hold_items(&config, &requested)?;
    let expiry = now + Duration::seconds(HOLD_TTL_SECONDS);

    // Commit the hold, seat claims and idempotency record together (L19).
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

// -----------------------------------------------------------------------------
// Reservation rules and pricing (L15, L16, L30)
// -----------------------------------------------------------------------------

/// Sort once so retries compare the same seat set regardless of input order (L11).
fn validate_seat_selection(requested: &mut [SeatId]) -> Result<(), ServiceError> {
    requested.sort();
    if !(1..=MAX_SEATS_PER_HOLD).contains(&requested.len())
        || requested.windows(2).any(|pair| pair[0] == pair[1])
    {
        return Err(ServiceError::InvalidSeatSelection);
    }
    Ok(())
}

/// Check sales, competing claims and the customer's quota while holding the locks (L19).
async fn check_availability(
    tx: &mut impl HoldTransaction,
    config: &SessionInventory,
    session: &SessionId,
    customer: &CustomerId,
    requested: &[SeatId],
    now: DateTime<Utc>,
) -> Result<(), ServiceError> {
    if now < config.sales_open_at || now >= config.sales_close_at {
        return Err(ServiceError::SalesClosed);
    }
    if tx.any_seat_claimed(session, requested, now).await? {
        return Err(ServiceError::SeatAlreadyReserved);
    }
    let count = tx.active_hold_seat_count(session, customer, now).await?;
    if count + requested.len() as i64 > MAX_ACTIVE_SEATS_PER_CUSTOMER {
        return Err(ServiceError::CustomerHoldLimitExceeded);
    }
    Ok(())
}

/// Use the configured seat prices and add them in integer cents (L30).
pub(super) fn build_hold_items(
    config: &SessionInventory,
    requested: &[SeatId],
) -> Result<(Vec<HoldItem>, Money), ServiceError> {
    let mut total = Money::eur(0);
    let mut items = Vec::new();
    for seat_id in requested {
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
    Ok((items, total))
}

// -----------------------------------------------------------------------------
// Hold release (L11, L15, L19)
// -----------------------------------------------------------------------------

/// Releases a customer's hold subject to the supplied version check.
/// Expired and previously released holds remain idempotent when
/// the precondition is satisfied.
pub(crate) async fn release_hold(
    holds: &impl HoldReleaser,
    hold: HoldId,
    customer: &CustomerId,
    matches_version: impl FnOnce(u32) -> bool + Send,
) -> Result<(), ServiceError> {
    holds.release_owned(hold, customer, matches_version).await
}
