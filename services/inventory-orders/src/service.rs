//! Business rules and transaction boundaries for inventory, holds, and orders.

use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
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

fn date(value: &Value) -> Option<DateTime<Utc>> {
    value.as_str()?.parse().ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Provision {
    configuration_version: i64,
    event_id: String,
    organiser_id: String,
    venue_id: String,
    plan_id: String,
    sales_open_at: DateTime<Utc>,
    sales_close_at: DateTime<Utc>,
    starts_at: DateTime<Utc>,
    seats: Vec<Value>,
}

/// Checks the session dates, seat IDs, and EUR prices, then returns the configuration version.
pub(crate) fn validate_configuration(data: &Value) -> Option<i64> {
    let config: Provision = serde_json::from_value(data.clone()).ok()?;

    let mut unique = HashSet::new();
    let invalid_seats = config.seats.iter().any(|seat| {
        let valid_fields = ["seatId", "sector", "row", "number", "priceTierId"]
            .iter()
            .all(|field| seat[*field].as_str().is_some_and(|value| !value.is_empty()));
        !valid_fields
            || !unique.insert(seat["seatId"].as_str())
            || price(&seat["unitPrice"]).is_none_or(|amount| amount > u64::MAX / 10)
    });

    if config.configuration_version < 1
        || config.sales_open_at >= config.sales_close_at
        || config.sales_close_at > config.starts_at
        || config.seats.is_empty()
        || invalid_seats
        || [
            &config.event_id,
            &config.organiser_id,
            &config.venue_id,
            &config.plan_id,
        ]
        .iter()
        .any(|value| value.is_empty())
    {
        return None;
    }
    Some(config.configuration_version)
}

pub(crate) enum ProvisioningOutcome {
    Created(i64),
    Unchanged(i64),
    Conflict,
    InvalidConfiguration,
}

/// Decides the outcome of provisioning or retrying a session inventory (L15).
pub(crate) async fn provision_inventory(
    inventory: &impl InventoryStore,
    session_id: &str,
    configuration: &Value,
) -> Result<ProvisioningOutcome, ServiceError> {
    let Some(version) = validate_configuration(configuration) else {
        return Ok(ProvisioningOutcome::InvalidConfiguration);
    };

    if inventory
        .insert_configuration(session_id, configuration)
        .await?
    {
        return Ok(ProvisioningOutcome::Created(version));
    }

    match inventory.configuration(session_id).await? {
        Some(existing) if &existing == configuration => Ok(ProvisioningOutcome::Unchanged(version)),
        Some(_) => Ok(ProvisioningOutcome::Conflict),
        None => Err(ServiceError::InventoryNotFound),
    }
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
    let Some(config) = inventory.configuration(session_id).await? else {
        return Ok(SeatPageOutcome::InventoryNotFound);
    };
    let claimed = inventory.claimed_seats(session_id).await?;

    let mut seats: Vec<&Value> = config["seats"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|seat| sector.is_none_or(|sector| seat["sector"] == sector))
        .collect();
    seats.sort_by_key(|seat| ["sector", "row", "number", "seatId"].map(|key| seat[key].as_str()));

    let Some(offset) = offset.filter(|offset| *offset <= seats.len()) else {
        return Ok(SeatPageOutcome::InvalidCursor);
    };

    let end = offset.saturating_add(limit).min(seats.len());
    let items = seats[offset..end]
        .iter()
        .map(|seat| {
            let held = claimed.iter().any(|id| seat["seatId"] == id.as_str());

            SeatAvailabilityItem {
                seat_id: seat["seatId"].as_str().unwrap().to_owned(),
                sector: seat["sector"].as_str().unwrap().to_owned(),
                row: seat["row"].as_str().unwrap().to_owned(),
                number: seat["number"].as_str().unwrap().to_owned(),
                price_amount: seat["unitPrice"]["amount"].as_str().unwrap().to_owned(),
                availability: if held {
                    SeatAvailability::Held
                } else {
                    SeatAvailability::Free
                },
            }
        })
        .collect();

    Ok(SeatPageOutcome::Found {
        configuration_version: config["configurationVersion"].as_i64().unwrap(),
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
    let config = tx
        .lock_session_configuration(&session)
        .await?
        .ok_or(ServiceError::InventoryNotFound)?;
    let previous = tx.find_previous_hold(&session, &customer, &key).await?;
    if let Some((seats, response)) = previous {
        if seats != requested {
            return Err(ServiceError::HoldKeyReused);
        }
        tx.commit().await?;
        return Ok(response);
    }
    let now = tx.current_time().await?;
    if now < date(&config["salesOpenAt"]).unwrap() || now >= date(&config["salesCloseAt"]).unwrap()
    {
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
        let seat = config["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|seat| seat["seatId"] == seat_id.as_str())
            .ok_or(ServiceError::SeatNotFound)?;
        total += price(&seat["unitPrice"]).unwrap();
        items.push(json!({"seatId":seat_id,"priceTierId":seat["priceTierId"],"unitPrice":seat["unitPrice"]}));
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
        .unwrap()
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
