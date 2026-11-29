//! Rules and transactions of holds and orders on PostgreSQL (L22, Lab03 db_tests): everything that
//! depends on locks, constraints or transactions, one rule per test, each on a database of its own.

use crate::domain::{CustomerId, HoldId, OrderId, RequestKey, SeatId, SessionId};
use crate::service::{ServiceError, create_order, place_hold};
use crate::store;
use crate::test_support::{
    closed_inventory, database, hold_number, open_inventory, seat, unreachable_database,
};
use serde_json::Value;
use sqlx::PgPool;

async fn provisioned(db: &PgPool, session: &str, configuration: &Value) {
    assert!(
        store::insert_configuration(db, session, configuration)
            .await
            .unwrap()
    );
}

async fn hold(
    db: &PgPool,
    session: &str,
    customer: &str,
    key: &str,
    seats: &[String],
) -> Result<Value, ServiceError> {
    let hold = place_hold(
        db,
        &SessionId::new(session),
        &CustomerId::new(customer),
        &RequestKey::unchecked(key),
        seats.iter().cloned().map(SeatId::new).collect(),
    )
    .await?;
    // Assertions read the hold as clients do: its published JSON
    Ok(serde_json::to_value(hold).unwrap())
}

/// Holds one seat for `customer-1` on `session-main` (3 open seats) and returns the hold.
async fn held_seat(db: &PgPool) -> Value {
    provisioned(db, "session-main", &open_inventory(3)).await;
    hold(db, "session-main", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap()
}

async fn order_of(db: &PgPool, hold: &Value, key: &str) -> Result<i64, ServiceError> {
    create_order(
        db,
        &CustomerId::new("customer-1"),
        &RequestKey::unchecked(key),
        HoldId::new(hold_number(hold)),
    )
    .await
    .map(OrderId::number)
}

#[tokio::test]
async fn an_invalid_seat_selection_is_refused_before_touching_the_database() {
    let db = unreachable_database();
    let selections: [(&str, Vec<String>); 4] = [
        ("no seats", vec![]),
        ("a blank seat", vec![String::new()]),
        ("the same seat twice", vec![seat(1), seat(1)]),
        ("eleven seats", (1..=11).map(seat).collect()),
    ];

    for (case, seats) in selections {
        let outcome = hold(&db, "session-main", "customer-1", "key", &seats).await;
        assert!(
            matches!(outcome, Err(ServiceError::InvalidSeatSelection)),
            "{case}"
        );
    }
}

// ------------------------------------------------------------ provisioned configurations

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_provisioned_configuration_is_stored_once_and_read_back_unchanged() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(2)).await;

    let second_insert = store::insert_configuration(&db, "session-main", &open_inventory(2))
        .await
        .unwrap();

    assert!(!second_insert);
    assert_eq!(
        store::configuration(&db, "session-main").await.unwrap(),
        Some(open_inventory(2))
    );
    assert_eq!(store::configuration(&db, "missing").await.unwrap(), None);
}

// ------------------------------------------------------------ holds

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_on_a_session_without_inventory_is_not_found() {
    let (_container, db) = database().await;

    let outcome = hold(&db, "missing", "customer-1", "key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::InventoryNotFound)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_reserves_its_seats_and_totals_their_prices() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(3)).await;

    let placed = hold(
        &db,
        "session-main",
        "customer-1",
        "hold-key",
        &[seat(2), seat(1)],
    )
    .await
    .unwrap();

    assert_eq!(placed["total"]["amount"], "24.00");
    assert_eq!(placed["items"][0]["seatId"], "seat-01");
    let mut claimed = store::claimed_seats(&db, "session-main").await.unwrap();
    claimed.sort();
    assert_eq!(claimed, ["seat-01", "seat-02"]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_retried_with_the_same_key_returns_the_stored_hold() {
    let (_container, db) = database().await;
    let first = held_seat(&db).await;

    let retry = hold(&db, "session-main", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap();

    assert_eq!(retry, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_hold_key_can_be_reused() {
    let (_container, db) = database().await;
    let first = held_seat(&db).await;

    // Move the request key past its replay window while keeping the hold (L11).
    sqlx::query(
        "UPDATE hold_idempotency
         SET expires_at = clock_timestamp() - interval '1 second'
         WHERE session_id = $1 AND customer_id = $2 AND request_key = $3",
    )
    .bind("session-main")
    .bind("customer-1")
    .bind("hold-key")
    .execute(&db)
    .await
    .unwrap();

    let second = hold(&db, "session-main", "customer-1", "hold-key", &[seat(2)])
        .await
        .unwrap();

    assert_ne!(second["holdId"], first["holdId"]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_key_reused_for_other_seats_is_refused() {
    let (_container, db) = database().await;
    held_seat(&db).await;

    let outcome = hold(&db, "session-main", "customer-1", "hold-key", &[seat(2)]).await;

    assert!(matches!(outcome, Err(ServiceError::HoldKeyReused)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_whose_key_is_being_processed_is_in_progress() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;
    // Another request holds the advisory lock of the same session, customer and key
    let mut in_flight = db.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 6830))")
        .bind("session-main:customer-1:busy-key")
        .execute(&mut *in_flight)
        .await
        .unwrap();

    let outcome = hold(&db, "session-main", "customer-1", "busy-key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::HoldInProgress)));
    in_flight.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_seat_held_by_another_customer_is_already_reserved() {
    let (_container, db) = database().await;
    held_seat(&db).await;

    let outcome = hold(&db, "session-main", "customer-2", "other-key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::SeatAlreadyReserved)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_seat_outside_the_inventory_is_not_found() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;

    let outcome = hold(&db, "session-main", "customer-1", "key", &[seat(99)]).await;

    assert!(matches!(outcome, Err(ServiceError::SeatNotFound)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_after_the_sales_window_is_refused() {
    let (_container, db) = database().await;
    provisioned(&db, "session-closed", &closed_inventory(1)).await;

    let outcome = hold(&db, "session-closed", "customer-1", "key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::SalesClosed)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_customer_cannot_hold_more_than_ten_seats_of_a_session() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(11)).await;
    let ten_seats: Vec<String> = (1..=10).map(seat).collect();
    hold(&db, "session-main", "customer-1", "ten-seats", &ten_seats)
        .await
        .unwrap();

    let outcome = hold(&db, "session-main", "customer-1", "eleventh", &[seat(11)]).await;

    assert!(matches!(
        outcome,
        Err(ServiceError::CustomerHoldLimitExceeded)
    ));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn fifty_concurrent_holds_reserve_one_seat_exactly_once() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;

    // Use a distinct key per customer so all requests compete for the seat (L22).
    let attempts: Vec<_> = (1..=50)
        .map(|buyer| {
            let db = db.clone();
            tokio::spawn(async move {
                hold(
                    &db,
                    "session-main",
                    &format!("buyer-{buyer}"),
                    &format!("key-{buyer}"),
                    &[seat(1)],
                )
                .await
            })
        })
        .collect();
    let mut outcomes = Vec::new();
    for attempt in attempts {
        outcomes.push(attempt.await.unwrap());
    }

    assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
    assert!(
        outcomes
            .iter()
            .filter(|outcome| outcome.is_err())
            .all(|outcome| matches!(outcome, Err(ServiceError::SeatAlreadyReserved))),
        "every refused hold must be a seat conflict"
    );
    assert_eq!(
        store::claimed_seats(&db, "session-main").await.unwrap(),
        ["seat-01"]
    );
}

// ------------------------------------------------------------ orders

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_converts_its_hold_and_keeps_the_seats_claimed() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;

    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    let stored = store::find_order(&db, order_id, "customer-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored["orderId"], format!("ord_{order_id}"));
    assert_eq!(stored["state"], "PENDING_PAYMENT");
    let (_, expired, converted) = store::find_hold(&db, hold_number(&held), "customer-1")
        .await
        .unwrap()
        .unwrap();
    assert!(!expired);
    assert!(converted);
    assert_eq!(
        store::claimed_seats(&db, "session-main").await.unwrap(),
        ["seat-01"]
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_retried_with_the_same_key_returns_the_same_order() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let first = order_of(&db, &held, "order-key").await.unwrap();

    let retry = order_of(&db, &held, "order-key").await.unwrap();

    assert_eq!(retry, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_order_key_can_be_reused() {
    let (_container, db) = database().await;
    let first_hold = held_seat(&db).await;
    let first_order = order_of(&db, &first_hold, "order-key").await.unwrap();

    // Move the request key past its replay window while keeping the order (L11).
    sqlx::query(
        "UPDATE order_idempotency
         SET expires_at = clock_timestamp() - interval '1 second'
         WHERE customer_id = $1 AND request_key = $2",
    )
    .bind("customer-1")
    .bind("order-key")
    .execute(&db)
    .await
    .unwrap();

    let second_hold = hold(
        &db,
        "session-main",
        "customer-1",
        "second-hold-key",
        &[seat(2)],
    )
    .await
    .unwrap();
    let second_order = order_of(&db, &second_hold, "order-key").await.unwrap();

    assert_ne!(first_order, second_order);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn purging_expired_keys_preserves_holds_orders_and_valid_keys() {
    let (_container, db) = database().await;
    let first_hold = held_seat(&db).await;
    let first_order = order_of(&db, &first_hold, "order-key").await.unwrap();

    let second_hold = hold(
        &db,
        "session-main",
        "customer-1",
        "second-hold-key",
        &[seat(2)],
    )
    .await
    .unwrap();
    let second_order = order_of(&db, &second_hold, "second-order-key")
        .await
        .unwrap();

    // Expire only the request keys for the first hold and order.
    sqlx::query(
        "UPDATE hold_idempotency
         SET expires_at = clock_timestamp() - interval '1 second'
         WHERE request_key = $1",
    )
    .bind("hold-key")
    .execute(&db)
    .await
    .unwrap();

    sqlx::query(
        "UPDATE order_idempotency
         SET expires_at = clock_timestamp() - interval '1 second'
         WHERE request_key = $1",
    )
    .bind("order-key")
    .execute(&db)
    .await
    .unwrap();

    store::purge_expired_idempotency_keys(&db).await.unwrap();

    let remaining_hold_keys: Vec<String> =
        sqlx::query_scalar("SELECT request_key FROM hold_idempotency")
            .fetch_all(&db)
            .await
            .unwrap();
    let remaining_order_keys: Vec<String> =
        sqlx::query_scalar("SELECT request_key FROM order_idempotency")
            .fetch_all(&db)
            .await
            .unwrap();

    assert_eq!(remaining_hold_keys, ["second-hold-key"]);
    assert_eq!(remaining_order_keys, ["second-order-key"]);

    let hold_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM holds ORDER BY id")
        .fetch_all(&db)
        .await
        .unwrap();
    let order_ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM orders ORDER BY id")
        .fetch_all(&db)
        .await
        .unwrap();

    assert_eq!(
        hold_ids,
        [hold_number(&first_hold), hold_number(&second_hold)]
    );
    assert_eq!(order_ids, [first_order, second_order]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_key_reused_for_another_hold_is_refused() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    order_of(&db, &held, "order-key").await.unwrap();
    let other = hold(
        &db,
        "session-main",
        "customer-1",
        "another-hold",
        &[seat(2)],
    )
    .await
    .unwrap();

    let outcome = order_of(&db, &other, "order-key").await;

    assert!(matches!(outcome, Err(ServiceError::OrderKeyReused)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_second_order_on_a_converted_hold_is_refused() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    order_of(&db, &held, "order-key").await.unwrap();

    let outcome = order_of(&db, &held, "another-order-key").await;

    assert!(matches!(outcome, Err(ServiceError::HoldInactive)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_hold_releases_its_seats_and_cannot_become_an_order() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    // Ten minutes pass: the hold and its seat claim expire
    for expire in [
        "UPDATE holds SET expires_at = now() - interval '1 second' WHERE id = $1",
        "UPDATE seat_claims SET expires_at = now() - interval '1 second' WHERE hold_id = $1",
    ] {
        sqlx::query(expire)
            .bind(hold_number(&held))
            .execute(&db)
            .await
            .unwrap();
    }

    let outcome = order_of(&db, &held, "order-key").await;

    assert!(matches!(outcome, Err(ServiceError::HoldInactive)));
    assert!(
        store::find_hold(&db, hold_number(&held), "customer-1")
            .await
            .unwrap()
            .unwrap()
            .1
    );
    assert!(
        store::claimed_seats(&db, "session-main")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_whose_key_is_being_processed_is_in_progress() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let mut in_flight = db.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 6831))")
        .bind("customer-1:busy-order")
        .execute(&mut *in_flight)
        .await
        .unwrap();

    let outcome = order_of(&db, &held, "busy-order").await;

    assert!(matches!(outcome, Err(ServiceError::OrderInProgress)));
    in_flight.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn holds_and_orders_belong_to_their_customer_only() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    let foreign_order = create_order(
        &db,
        &CustomerId::new("customer-2"),
        &RequestKey::unchecked("key"),
        HoldId::new(hold_number(&held)),
    )
    .await;

    assert!(matches!(foreign_order, Err(ServiceError::HoldNotFound)));
    assert!(
        store::find_hold(&db, hold_number(&held), "customer-2")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store::find_order(&db, order_id, "customer-2")
            .await
            .unwrap()
            .is_none()
    );
}
