//! Business rules and transaction boundaries for inventory, holds, and orders.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::domain::{
    CustomerId, Hold, HoldId, HoldItem, HoldState, Money, Order, OrderId, RequestKey, SeatId,
    SessionId,
};

mod ports;

pub(crate) use ports::{
    HoldReader, HoldTransaction, HoldTransactions, InventoryStore, OrderReader, OrderTransaction,
    OrderTransactions,
};

/// Describes failures that can occur while reserving seats or creating an order.
#[derive(Debug)]
pub(crate) enum ServiceError {
    InvalidSeatSelection,
    HoldInProgress,
    InventoryNotFound,
    HoldKeyReused,
    SalesClosed,
    SeatAlreadyReserved,
    CustomerHoldLimitExceeded,
    SeatNotFound,
    OrderInProgress,
    OrderKeyReused,
    HoldNotFound,
    HoldInactive,
    Database(Box<dyn std::error::Error + Send + Sync>),
}

/// The frozen seat configuration of a session, as Catalogue sends it and as it is stored (L12: the body is
/// bound strictly to this type, so an unknown field or a value of the wrong type is a 400 before any rule runs).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SessionInventory {
    pub configuration_version: i64,
    pub event_id: String,
    pub organiser_id: String,
    pub venue_id: String,
    pub plan_id: String,
    pub sales_open_at: DateTime<Utc>,
    pub sales_close_at: DateTime<Utc>,
    pub starts_at: DateTime<Utc>,
    pub seats: Vec<InventorySeat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct InventorySeat {
    pub seat_id: SeatId,
    pub sector: String,
    pub row: String,
    pub number: String,
    pub price_tier_id: String,
    pub unit_price: Money,
}

/// One rule broken by one field of a request, reported in the `errors` member of a 422 (L13, L16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldViolation {
    pub field: String,
    pub code: &'static str,
    pub detail: String,
}

impl FieldViolation {
    pub(crate) fn new(
        field: impl Into<String>,
        code: &'static str,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            field: field.into(),
            code,
            detail: detail.into(),
        }
    }
}

/// Checks the session dates, seat IDs, and EUR prices, then returns the configuration version.
/// Every broken rule is collected, so the caller learns all of them in one answer (L16).
pub(crate) fn validate_configuration(
    config: &SessionInventory,
) -> Result<i64, Vec<FieldViolation>> {
    let mut violations = Vec::new();
    let mut required = |field: String, value: &str| {
        if value.is_empty() {
            violations.push(FieldViolation::new(field, "required", "must not be empty"));
        }
    };

    required("eventId".into(), &config.event_id);
    required("organiserId".into(), &config.organiser_id);
    required("venueId".into(), &config.venue_id);
    required("planId".into(), &config.plan_id);
    for (index, seat) in config.seats.iter().enumerate() {
        let path = |field: &str| format!("seats[{index}].{field}");
        required(path("seatId"), seat.seat_id.as_str());
        required(path("sector"), &seat.sector);
        required(path("row"), &seat.row);
        required(path("number"), &seat.number);
        required(path("priceTierId"), &seat.price_tier_id);
    }

    if config.configuration_version < 1 {
        violations.push(FieldViolation::new(
            "configurationVersion",
            "invalid_value",
            "must be at least 1",
        ));
    }
    if config.sales_open_at >= config.sales_close_at {
        violations.push(FieldViolation::new(
            "salesOpenAt",
            "invalid_range",
            "must be earlier than salesCloseAt",
        ));
    }
    if config.sales_close_at > config.starts_at {
        violations.push(FieldViolation::new(
            "salesCloseAt",
            "invalid_range",
            "must not be later than startsAt",
        ));
    }
    if config.seats.is_empty() {
        violations.push(FieldViolation::new(
            "seats",
            "invalid_size",
            "must contain at least one seat",
        ));
    }

    let mut unique = HashSet::new();
    for (index, seat) in config.seats.iter().enumerate() {
        if !seat.seat_id.as_str().is_empty() && !unique.insert(seat.seat_id.as_str()) {
            violations.push(FieldViolation::new(
                format!("seats[{index}].seatId"),
                "duplicate",
                format!("seat '{}' appears more than once", seat.seat_id),
            ));
        }
        if seat.unit_price.currency != "EUR" {
            violations.push(FieldViolation::new(
                format!("seats[{index}].unitPrice.currency"),
                "invalid_value",
                "must be EUR",
            ));
        } else if seat
            .unit_price
            .cents()
            .is_none_or(|amount| amount > u64::MAX / 10)
        {
            violations.push(FieldViolation::new(
                format!("seats[{index}].unitPrice.amount"),
                "invalid_format",
                "must be a decimal amount with two fractional digits",
            ));
        }
    }

    if violations.is_empty() {
        Ok(config.configuration_version)
    } else {
        violations.sort_by(|a, b| a.field.cmp(&b.field));
        Err(violations)
    }
}

pub(crate) enum ProvisioningOutcome {
    Created(i64),
    Unchanged(i64),
    Conflict,
    InvalidConfiguration(Vec<FieldViolation>),
}

/// Decides the outcome of provisioning or retrying a session inventory (L15).
pub(crate) async fn provision_inventory(
    inventory: &impl InventoryStore,
    session: &SessionId,
    configuration: &SessionInventory,
) -> Result<ProvisioningOutcome, ServiceError> {
    let version = match validate_configuration(configuration) {
        Ok(version) => version,
        Err(violations) => return Ok(ProvisioningOutcome::InvalidConfiguration(violations)),
    };

    if inventory
        .insert_configuration(session, configuration)
        .await?
    {
        return Ok(ProvisioningOutcome::Created(version));
    }

    // Compared as values: an identical retry is equal whatever the offsets of its instants
    match inventory.configuration(session).await? {
        Some(existing) if &existing == configuration => Ok(ProvisioningOutcome::Unchanged(version)),
        Some(_) => Ok(ProvisioningOutcome::Conflict),
        None => Err(ServiceError::InventoryNotFound),
    }
}

/// A stored value that no longer has the shape the service wrote: a fault of this service, never of the client.
pub(crate) fn corrupt(what: &str) -> ServiceError {
    ServiceError::Database(format!("stored {what} does not have the expected shape").into())
}

pub(crate) enum SeatAvailability {
    Free,
    Held,
}

pub(crate) struct SeatAvailabilityItem {
    pub seat_id: SeatId,
    pub sector: String,
    pub row: String,
    pub number: String,
    pub price_amount: String,
    pub availability: SeatAvailability,
}

pub(crate) enum SeatPageOutcome {
    Found {
        configuration_version: i64,
        items: Vec<SeatAvailabilityItem>,
        next_offset: Option<usize>,
    },
    InventoryNotFound,
    InvalidCursor,
}

/// Builds a page of seats with their current availability (L15).
pub(crate) async fn get_seat_page(
    inventory: &impl InventoryStore,
    session: &SessionId,
    sector: Option<&str>,
    offset: Option<usize>,
    limit: usize,
) -> Result<SeatPageOutcome, ServiceError> {
    let Some(config) = inventory.configuration(session).await? else {
        return Ok(SeatPageOutcome::InventoryNotFound);
    };
    let claimed: HashSet<SeatId> = inventory
        .claimed_seats(session)
        .await?
        .into_iter()
        .collect();

    let mut seats: Vec<&InventorySeat> = config
        .seats
        .iter()
        .filter(|seat| sector.is_none_or(|sector| seat.sector == sector))
        .collect();
    seats.sort_by_key(|seat| (&seat.sector, &seat.row, &seat.number, &seat.seat_id));

    let Some(offset) = offset.filter(|offset| *offset <= seats.len()) else {
        return Ok(SeatPageOutcome::InvalidCursor);
    };

    let end = offset.saturating_add(limit).min(seats.len());
    let items = seats[offset..end]
        .iter()
        .map(|seat| SeatAvailabilityItem {
            seat_id: seat.seat_id.clone(),
            sector: seat.sector.clone(),
            row: seat.row.clone(),
            number: seat.number.clone(),
            price_amount: seat.unit_price.amount.clone(),
            availability: if claimed.contains(&seat.seat_id) {
                SeatAvailability::Held
            } else {
                SeatAvailability::Free
            },
        })
        .collect();

    Ok(SeatPageOutcome::Found {
        configuration_version: config.configuration_version,
        items,
        next_offset: (end < seats.len()).then_some(end),
    })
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
    if !(1..=10).contains(&requested.len())
        || requested.iter().any(|seat| seat.as_str().is_empty())
        || requested.windows(2).any(|pair| pair[0] == pair[1])
    {
        return Err(ServiceError::InvalidSeatSelection);
    }

    let mut tx = holds.begin_hold().await?;
    if !tx.try_lock_request(session, customer, key).await? {
        return Err(ServiceError::HoldInProgress);
    }

    // Hold and order creation lock the same session row to serialize seat-claim updates (L19).
    let config = tx
        .lock_session_configuration(session)
        .await?
        .ok_or(ServiceError::InventoryNotFound)?;
    if let Some((seats, previous)) = tx.find_previous_hold(session, customer, key).await? {
        if seats != requested {
            return Err(ServiceError::HoldKeyReused);
        }
        tx.commit().await?;
        return Ok(previous);
    }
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
    let mut total = 0;
    let mut items = Vec::new();
    for seat_id in &requested {
        let seat = config
            .seats
            .iter()
            .find(|seat| &seat.seat_id == seat_id)
            .ok_or(ServiceError::SeatNotFound)?;
        total += seat
            .unit_price
            .cents()
            .ok_or_else(|| corrupt("seat price"))?;
        items.push(HoldItem {
            seat_id: seat_id.clone(),
            price_tier_id: seat.price_tier_id.clone(),
            unit_price: seat.unit_price.clone(),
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
        total: Money::eur(total),
        state: HoldState::Active,
        created_at: now,
        expires_at: expiry,
        version: HoldState::Active.version(),
    };
    tx.save_hold(&hold).await?;
    tx.save_hold_idempotency(session, customer, key, hold_id, now)
        .await?;
    tx.commit().await?;
    Ok(hold)
}

/// Converts an active hold into a pending-payment order.
/// Commits the order, hold conversion, seat claims, and payment task together (L19).
/// Saves the idempotency record in the same transaction so a retry can return the original order ID (L11).
pub(crate) async fn create_order(
    orders: &impl OrderTransactions,
    customer: &CustomerId,
    key: &RequestKey,
    hold_id: HoldId,
) -> Result<OrderId, ServiceError> {
    let mut tx = orders.begin_order().await?;
    if !tx.try_lock_request(customer, key).await? {
        return Err(ServiceError::OrderInProgress);
    }
    if let Some((order_id, recorded_hold)) = tx.find_previous_order(customer, key).await? {
        if recorded_hold != hold_id {
            return Err(ServiceError::OrderKeyReused);
        }
        tx.commit().await?;
        return Ok(order_id);
    }

    tx.lock_session_for_hold(hold_id, customer)
        .await?
        .ok_or(ServiceError::HoldNotFound)?;
    let hold = tx.read_locked_hold(hold_id).await?;
    // The lifecycle decides: only an active hold becomes an order (L16)
    let converted = hold
        .state
        .convert()
        .map_err(|_| ServiceError::HoldInactive)?;
    let hold = hold.in_state(converted);

    let (order_id, now) = tx.insert_order(hold_id, customer, key).await?;
    let order = Order::awaiting_payment(order_id, &hold, now);
    tx.save_order_and_convert_hold(&order).await?;
    tx.save_order_idempotency(customer, key, order_id, now)
        .await?;
    tx.commit().await?;
    Ok(order_id)
}

/// Loads an order visible to the authenticated customer.
pub(crate) async fn get_customer_order(
    orders: &impl OrderReader,
    order: OrderId,
    customer: &CustomerId,
) -> Result<Option<Order>, ServiceError> {
    orders.find_order(order, customer).await
}

/// Loads the customer's hold in its current state (L15).
pub(crate) async fn get_customer_hold(
    holds: &impl HoldReader,
    hold: HoldId,
    customer: &CustomerId,
) -> Result<Option<Hold>, ServiceError> {
    holds.find_hold(hold, customer).await
}

#[cfg(test)]
mod tests;
