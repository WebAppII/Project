//! Shared inventory, hold and order fixtures (L21).
//! Sales windows use fixed dates and the service checks them against PostgreSQL time.

use crate::domain::{CustomerId, HoldId, OrderId, RequestKey, SeatId, SessionId};
use crate::holds::place_hold;
use crate::orders::create_order;
use crate::{service::ServiceError, store};
use serde_json::{Value, json};
use sqlx::PgPool;

/// The identifier of the seat number `index` in the fixtures: `seat-01`, `seat-02`, ...
pub(crate) fn seat(index: usize) -> String {
    format!("seat-{index:02}")
}

/// An inventory of `seat_count` seats at 12.00 EUR whose sales are open (2000 to 2100).
pub(crate) fn open_inventory(seat_count: usize) -> Value {
    inventory(
        seat_count,
        "2000-01-01T00:00:00Z",
        "2100-01-01T00:00:00Z",
        "2100-01-02T00:00:00Z",
    )
}

/// An inventory of `seat_count` seats whose sales closed in 2001.
pub(crate) fn closed_inventory(seat_count: usize) -> Value {
    inventory(
        seat_count,
        "2000-01-01T00:00:00Z",
        "2001-01-01T00:00:00Z",
        "2001-01-02T00:00:00Z",
    )
}

fn inventory(seat_count: usize, opens: &str, closes: &str, starts: &str) -> Value {
    json!({
        "configurationVersion": 1,
        "eventId": "event-1",
        "organiserId": "organiser-1",
        "venueId": "venue-1",
        "planId": "plan-1",
        "salesOpenAt": opens,
        "salesCloseAt": closes,
        "startsAt": starts,
        "seats": (1..=seat_count).map(|index| json!({
            "seatId": seat(index),
            "sector": "Main",
            "row": "A",
            "number": index.to_string(),
            "priceTierId": "standard",
            "unitPrice": {"amount": "12.00", "currency": "EUR"}
        })).collect::<Vec<_>>()
    })
}

/// The numeric id behind the `hold_<n>` identifier of a hold response.
pub(crate) fn hold_number(hold: &Value) -> i64 {
    hold["holdId"]
        .as_str()
        .and_then(|id| id.strip_prefix("hold_"))
        .and_then(|id| id.parse().ok())
        .expect("a hold response has an id of the form hold_<n>")
}

pub(crate) async fn provisioned(db: &PgPool, session: &str, configuration: &Value) {
    assert!(
        store::insert_configuration(db, session, configuration)
            .await
            .unwrap()
    );
}

pub(crate) async fn hold(
    db: &PgPool,
    session: &str,
    customer: &str,
    key: &str,
    seats: &[String],
) -> Result<Value, ServiceError> {
    let hold = place_hold(
        db,
        &SessionId::new(session).unwrap(),
        &CustomerId::new(customer).unwrap(),
        &RequestKey::unchecked(key),
        seats
            .iter()
            .cloned()
            .map(SeatId::new)
            .collect::<Option<Vec<_>>>()
            .ok_or(ServiceError::InvalidSeatSelection)?,
    )
    .await?;
    // Let tests inspect the published JSON representation of the hold.
    Ok(serde_json::to_value(hold).unwrap())
}

/// Holds one seat for `customer-1` on `session-main` (3 open seats) and returns the hold.
pub(crate) async fn held_seat(db: &PgPool) -> Value {
    provisioned(db, "session-main", &open_inventory(3)).await;
    hold(db, "session-main", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap()
}

pub(crate) async fn order_of(db: &PgPool, hold: &Value, key: &str) -> Result<i64, ServiceError> {
    create_order(
        db,
        &CustomerId::new("customer-1").unwrap(),
        &RequestKey::unchecked(key),
        HoldId::new(hold_number(hold)).unwrap(),
        "test-order-request",
    )
    .await
    .map(OrderId::number)
}
