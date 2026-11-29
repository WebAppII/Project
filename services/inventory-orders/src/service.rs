//! Business rules and transaction boundaries for inventory, holds, and orders.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

use crate::price;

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
#[derive(Debug, Clone, Deserialize, Serialize)]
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

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct InventorySeat {
    pub seat_id: String,
    pub sector: String,
    pub row: String,
    pub number: String,
    pub price_tier_id: String,
    pub unit_price: Money,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Money {
    pub amount: String,
    pub currency: String,
}

impl Money {
    /// The amount in integer cents, or `None` when it is not a well-formed EUR amount.
    fn cents(&self) -> Option<u64> {
        price(&self.amount, &self.currency)
    }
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
        required(path("seatId"), &seat.seat_id);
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
        if !seat.seat_id.is_empty() && !unique.insert(seat.seat_id.as_str()) {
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
    session_id: &str,
    configuration: &SessionInventory,
) -> Result<ProvisioningOutcome, ServiceError> {
    let version = match validate_configuration(configuration) {
        Ok(version) => version,
        Err(violations) => return Ok(ProvisioningOutcome::InvalidConfiguration(violations)),
    };
    // Stored in its normalised form, so an identical retry compares equal whatever the offsets it used
    let stored = serde_json::to_value(configuration)
        .map_err(|error| ServiceError::Database(Box::new(error)))?;

    if inventory.insert_configuration(session_id, &stored).await? {
        return Ok(ProvisioningOutcome::Created(version));
    }

    match inventory.configuration(session_id).await? {
        Some(existing) if existing == stored => Ok(ProvisioningOutcome::Unchanged(version)),
        Some(_) => Ok(ProvisioningOutcome::Conflict),
        None => Err(ServiceError::InventoryNotFound),
    }
}

/// A stored value that no longer has the shape the service wrote: a fault of this service, never of the client.
fn corrupt(what: &str) -> ServiceError {
    ServiceError::Database(format!("stored {what} does not have the expected shape").into())
}

/// Parses a stored session configuration once, so the rest of the use case works on typed values.
fn stored_configuration(value: Value) -> Result<SessionInventory, ServiceError> {
    serde_json::from_value(value).map_err(|_| corrupt("session configuration"))
}

pub(crate) enum SeatAvailability {
    Free,
    Held,
}

pub(crate) struct SeatAvailabilityItem {
    pub seat_id: String,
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
    session_id: &str,
    sector: Option<&str>,
    offset: Option<usize>,
    limit: usize,
) -> Result<SeatPageOutcome, ServiceError> {
    let Some(stored) = inventory.configuration(session_id).await? else {
        return Ok(SeatPageOutcome::InventoryNotFound);
    };
    let config = stored_configuration(stored)?;
    let claimed: HashSet<String> = inventory
        .claimed_seats(session_id)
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
/// An identical retry within the 24-hour replay window returns the original response (L11).
pub(crate) async fn place_hold(
    holds: &impl HoldTransactions,
    session: String,
    customer: String,
    key: String,
    mut requested: Vec<String>,
) -> Result<Value, ServiceError> {
    requested.sort();
    if !(1..=10).contains(&requested.len())
        || requested.iter().any(String::is_empty)
        || requested.windows(2).any(|pair| pair[0] == pair[1])
    {
        return Err(ServiceError::InvalidSeatSelection);
    }

    let mut tx = holds.begin_hold().await?;
    let available_key = tx.try_lock_request(&session, &customer, &key).await?;
    if !available_key {
        return Err(ServiceError::HoldInProgress);
    }

    // Hold and order creation lock the same session row to serialize seat-claim updates (L19).
    let stored = tx
        .lock_session_configuration(&session)
        .await?
        .ok_or(ServiceError::InventoryNotFound)?;
    let config = stored_configuration(stored)?;
    let previous = tx.find_previous_hold(&session, &customer, &key).await?;
    if let Some((seats, response)) = previous {
        if seats != requested {
            return Err(ServiceError::HoldKeyReused);
        }
        tx.commit().await?;
        return Ok(response);
    }
    let now = tx.current_time().await?;
    if now < config.sales_open_at || now >= config.sales_close_at {
        return Err(ServiceError::SalesClosed);
    }
    let claimed = tx.any_seat_claimed(&session, &requested, now).await?;
    if claimed {
        return Err(ServiceError::SeatAlreadyReserved);
    }
    let count = tx.active_hold_seat_count(&session, &customer, now).await?;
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
        items.push(
            json!({"seatId":seat_id,"priceTierId":seat.price_tier_id,"unitPrice":seat.unit_price}),
        );
    }
    let expiry = now + Duration::seconds(600);
    let id = tx
        .insert_hold(&session, &customer, &key, expiry, &requested)
        .await?;
    tx.reserve_seats_for_hold(&session, &requested, id, now, expiry)
        .await?;
    let response = json!({"holdId":format!("hold_{id}"),"sessionId":session,"customerId":customer,
        "items":items,"total":{"amount":format!("{}.{:02}",total/100,total%100),"currency":"EUR"},
        "createdAt":now,"expiresAt":expiry,"state":"ACTIVE","version":1});
    tx.save_hold_response(id, &response).await?;
    tx.save_hold_idempotency(&session, &customer, &key, id, now)
        .await?;
    tx.commit().await?;
    Ok(response)
}

/// Converts an active hold into a pending-payment order.
/// Commits the order, hold conversion, seat claims, and payment task together (L19).
/// Saves the idempotency record in the same transaction so a retry can return the original order ID (L11).
pub(crate) async fn create_order(
    orders: &impl OrderTransactions,
    customer: &str,
    key: &str,
    hold_id: i64,
    hold_reference: &str,
) -> Result<i64, ServiceError> {
    let mut tx = orders.begin_order().await?;
    let locked = tx.try_lock_request(customer, key).await?;
    if !locked {
        return Err(ServiceError::OrderInProgress);
    }
    let existing = tx.find_previous_order(customer, key).await?;
    if let Some((order_id, recorded_hold)) = existing {
        if recorded_hold != hold_id {
            return Err(ServiceError::OrderKeyReused);
        }
        tx.commit().await?;
        return Ok(order_id);
    }

    let session = tx
        .lock_session_for_hold(hold_id, customer)
        .await?
        .ok_or(ServiceError::HoldNotFound)?;
    let (hold, expired, converted) = tx.read_locked_hold(hold_id).await?;
    if expired || converted {
        return Err(ServiceError::HoldInactive);
    }

    let (order_id, now) = tx.insert_order(hold_id, customer, key).await?;
    let items: Vec<Value> = hold["items"]
        .as_array()
        .ok_or_else(|| corrupt("hold items"))?
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let mut item = item.clone();
            item["orderItemId"] = json!(format!("item_{order_id}_{}", index + 1));
            item
        })
        .collect();
    let order = json!({"orderId":format!("ord_{order_id}"),"customerId":customer,
        "sessionId":session,"holdId":hold_reference,"items":items,"total":hold["total"],
        "state":"PENDING_PAYMENT","paymentId":null,"paymentState":"NOT_STARTED",
        "checkoutUrl":null,"checkoutExpiresAt":null,"createdAt":now,"updatedAt":now,"version":1});
    tx.save_order_and_convert_hold(order_id, &order, &session, hold_id)
        .await?;
    tx.save_order_idempotency(customer, key, order_id, now)
        .await?;
    tx.commit().await?;
    Ok(order_id)
}

/// Loads an order visible to the authenticated customer.
pub(crate) async fn get_customer_order(
    orders: &impl OrderReader,
    order_id: i64,
    customer: &str,
) -> Result<Option<Value>, ServiceError> {
    orders.find_order(order_id, customer).await
}

pub(crate) enum HoldState {
    Active,
    Expired,
    Converted,
}

/// Loads the customer's hold and determines its current state (L15).
pub(crate) async fn get_customer_hold(
    holds: &impl HoldReader,
    hold_id: i64,
    customer: &str,
) -> Result<Option<(Value, HoldState)>, ServiceError> {
    let Some((response, expired, converted)) = holds.find_hold(hold_id, customer).await? else {
        return Ok(None);
    };
    let state = if converted {
        HoldState::Converted
    } else if expired {
        HoldState::Expired
    } else {
        HoldState::Active
    };

    Ok(Some((response, state)))
}

#[cfg(test)]
mod tests;
