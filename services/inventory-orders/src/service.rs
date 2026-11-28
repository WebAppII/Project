//! Business rules and transaction boundaries for inventory, holds, and orders.

use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

use crate::price;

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
    Database(sqlx::Error),
}

impl From<sqlx::Error> for ServiceError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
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

/// Reserves the requested seats for ten minutes.
/// An identical retry returns the stored response for the original hold.
pub(crate) async fn place_hold(
    db: &sqlx::PgPool,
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

    let mut tx = db.begin().await?;
    let lock_key = format!("{session}:{customer}:{key}");
    let available_key = crate::store::try_lock_hold_key(&mut tx, &lock_key).await?;
    if !available_key {
        return Err(ServiceError::HoldInProgress);
    }

    // Hold and order creation lock the same session row before changing seat claims.
    let config = crate::store::lock_session_configuration(&mut tx, &session)
        .await?
        .ok_or(ServiceError::InventoryNotFound)?;
    let previous = crate::store::find_previous_hold(&mut tx, &session, &customer, &key).await?;
    if let Some((seats, response)) = previous {
        if seats != requested {
            return Err(ServiceError::HoldKeyReused);
        }
        tx.commit().await?;
        return Ok(response);
    }
    let now = crate::store::database_time(&mut tx).await?;
    if now < date(&config["salesOpenAt"]).unwrap() || now >= date(&config["salesCloseAt"]).unwrap()
    {
        return Err(ServiceError::SalesClosed);
    }
    let claimed = crate::store::any_seat_claimed(&mut tx, &session, &requested, now).await?;
    if claimed {
        return Err(ServiceError::SeatAlreadyReserved);
    }
    let count = crate::store::active_hold_seat_count(&mut tx, &session, &customer, now).await?;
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
    let id =
        crate::store::insert_hold(&mut tx, &session, &customer, &key, expiry, &requested).await?;
    crate::store::reserve_seats_for_hold(&mut tx, &session, &requested, id, now, expiry).await?;
    let response = json!({"holdId":format!("hold_{id}"),"sessionId":session,"customerId":customer,
        "items":items,"total":{"amount":format!("{}.{:02}",total/100,total%100),"currency":"EUR"},
        "createdAt":now,"expiresAt":expiry,"state":"ACTIVE","version":1});
    crate::store::save_hold_response(&mut tx, id, &response).await?;
    tx.commit().await?;
    Ok(response)
}

/// Converts an active hold into a pending-payment order.
/// The order, hold conversion, seat claims, and payment task are committed together.
pub(crate) async fn create_order(
    db: &sqlx::PgPool,
    customer: &str,
    key: &str,
    hold_id: i64,
    hold_reference: &str,
) -> Result<i64, ServiceError> {
    let mut tx = db.begin().await?;

    let lock_key = format!("{customer}:{key}");
    let locked = crate::store::try_lock_order_key(&mut tx, &lock_key).await?;
    if !locked {
        return Err(ServiceError::OrderInProgress);
    }
    let existing = crate::store::find_previous_order(&mut tx, customer, key).await?;
    if let Some((order_id, recorded_hold)) = existing {
        if recorded_hold != hold_id {
            return Err(ServiceError::OrderKeyReused);
        }
        tx.commit().await?;
        return Ok(order_id);
    }

    let session = crate::store::lock_session_for_hold(&mut tx, hold_id, &customer)
        .await?
        .ok_or(ServiceError::HoldNotFound)?;
    let (hold, expired, converted) = crate::store::read_locked_hold(&mut tx, hold_id).await?;
    if expired || converted {
        return Err(ServiceError::HoldInactive);
    }

    let (order_id, now) = crate::store::insert_order(&mut tx, hold_id, &customer, &key).await?;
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
    crate::store::save_order_and_convert_hold(&mut tx, order_id, &order, &session, hold_id).await?;
    tx.commit().await?;
    Ok(order_id)
}

#[cfg(test)]
mod tests {
    //! Validation rules as pure functions; holds and orders on PostgreSQL are tested in db_tests.rs.
    use super::{ServiceError, validate_configuration};
    use serde_json::{Value, json};

    fn valid_configuration() -> Value {
        json!({
            "configurationVersion": 1,
            "eventId": "event-1",
            "organiserId": "organiser-1",
            "venueId": "venue-1",
            "planId": "plan-1",
            "salesOpenAt": "2026-01-01T10:00:00Z",
            "salesCloseAt": "2027-07-10T19:00:00Z",
            "startsAt": "2027-07-10T19:00:00Z",
            "seats": [{
                "seatId": "seat-1",
                "sector": "Main",
                "row": "A",
                "number": "1",
                "priceTierId": "standard",
                "unitPrice": {"amount": "12.00", "currency": "EUR"}
            }]
        })
    }

    // ------------------------------------------------------------ pure rules

    #[test]
    fn converts_database_errors_to_service_errors() {
        let error = ServiceError::from(sqlx::Error::RowNotFound);
        assert!(matches!(
            error,
            ServiceError::Database(sqlx::Error::RowNotFound)
        ));
    }

    #[test]
    fn accepts_complete_valid_inventory_configuration() {
        assert_eq!(validate_configuration(&valid_configuration()), Some(1));
    }

    #[test]
    fn rejects_invalid_top_level_data_and_timing() {
        assert_eq!(validate_configuration(&json!({})), None);

        let mut config = valid_configuration();
        config["configurationVersion"] = json!(0);
        assert_eq!(validate_configuration(&config), None);

        let mut config = valid_configuration();
        config["salesCloseAt"] = json!("2026-01-01T10:00:00Z");
        assert_eq!(validate_configuration(&config), None);

        let mut config = valid_configuration();
        config["salesCloseAt"] = json!("2027-07-10T19:00:01Z");
        assert_eq!(validate_configuration(&config), None);

        let mut config = valid_configuration();
        config["seats"] = json!([]);
        assert_eq!(validate_configuration(&config), None);

        for field in ["eventId", "organiserId", "venueId", "planId"] {
            let mut config = valid_configuration();
            config[field] = json!("");
            assert_eq!(validate_configuration(&config), None, "{field}");
        }
    }

    #[test]
    fn rejects_incomplete_duplicate_and_invalidly_priced_seats() {
        for field in ["seatId", "sector", "row", "number", "priceTierId"] {
            let mut config = valid_configuration();
            config["seats"][0][field] = json!("");
            assert_eq!(validate_configuration(&config), None, "{field}");
        }

        let mut config = valid_configuration();
        config["seats"][0]["priceTierId"] = Value::Null;
        assert_eq!(validate_configuration(&config), None);

        let mut config = valid_configuration();
        let duplicate = config["seats"][0].clone();
        config["seats"].as_array_mut().unwrap().push(duplicate);
        assert_eq!(validate_configuration(&config), None);

        let mut config = valid_configuration();
        config["seats"][0]
            .as_object_mut()
            .unwrap()
            .remove("unitPrice");
        assert_eq!(validate_configuration(&config), None);

        for price in [
            json!({"amount":"12.00","currency":"USD"}),
            json!({"amount":"012.00","currency":"EUR"}),
            json!({"amount":"12.0","currency":"EUR"}),
            json!({"amount":"184467440737095516.00","currency":"EUR"}),
            json!({"amount":"184467440737095516.16","currency":"EUR"}),
        ] {
            let mut config = valid_configuration();
            config["seats"][0]["unitPrice"] = price;
            assert_eq!(validate_configuration(&config), None);
        }
    }
}
