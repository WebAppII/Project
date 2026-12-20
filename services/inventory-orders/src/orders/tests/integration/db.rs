//! Orders on PostgreSQL (L22, Lab03 db_tests).
use crate::domain::{CustomerId, HoldId, RequestKey};
use crate::orders::service::create_order;
use crate::service::ServiceError;
use crate::store;
use crate::test_support::{database, held_seat, hold, hold_number, order_of, seat};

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
    let (_, expires_at, checked_at, converted) =
        store::find_hold(&db, hold_number(&held), "customer-1")
            .await
            .unwrap()
            .unwrap();
    assert!(expires_at > checked_at);
    assert!(converted);
    assert_eq!(
        store::claimed_seats(&db, "session-main").await.unwrap(),
        ["seat-01"]
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_corrupt_hold_snapshot_cannot_be_converted_into_an_order() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let hold_id = hold_number(&held);

    sqlx::query("UPDATE holds SET response = '{}'::jsonb WHERE id = $1")
        .bind(hold_id)
        .execute(&db)
        .await
        .unwrap();

    let outcome = order_of(&db, &held, "corrupt-hold-order").await;

    assert!(matches!(outcome, Err(ServiceError::Database(_))));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM orders WHERE hold_id = $1")
        .bind(hold_id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_payment_task_failure_rolls_back_the_order_and_hold_conversion() {
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let hold_id = hold_number(&held);

    // Fail the last write of the order transaction (L19).
    sqlx::query(
        "ALTER TABLE start_payment_tasks
         ADD CONSTRAINT reject_payment_task_in_test CHECK (false) NOT VALID",
    )
    .execute(&db)
    .await
    .unwrap();

    let outcome = order_of(&db, &held, "order-rollback-key").await;
    assert!(matches!(outcome, Err(ServiceError::Database(_))));

    let order_count: i64 = sqlx::query_scalar("SELECT count(*) FROM orders")
        .fetch_one(&db)
        .await
        .unwrap();
    let payment_task_count: i64 = sqlx::query_scalar("SELECT count(*) FROM start_payment_tasks")
        .fetch_one(&db)
        .await
        .unwrap();
    let (_, expires_at, checked_at, converted) = store::find_hold(&db, hold_id, "customer-1")
        .await
        .unwrap()
        .unwrap();
    let claim_expiry: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM seat_claims WHERE hold_id = $1")
            .bind(hold_id)
            .fetch_one(&db)
            .await
            .unwrap();

    assert_eq!(order_count, 0);
    assert_eq!(payment_task_count, 0);
    assert!(!converted);
    assert!(expires_at > checked_at);
    assert_eq!(claim_expiry, Some(expires_at));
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
    let (_, expires_at, checked_at, _) = store::find_hold(&db, hold_number(&held), "customer-1")
        .await
        .unwrap()
        .unwrap();
    assert!(expires_at <= checked_at);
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
        &CustomerId::new("customer-2").unwrap(),
        &RequestKey::unchecked("key"),
        HoldId::new(hold_number(&held)).unwrap(),
        "test-order-request",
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

#[tokio::test]
#[ignore = "requires Docker"]
async fn upgrading_preserves_tasks_without_an_original_request_id() {
    let (_container, db) = crate::test_support::empty_database().await;
    let migrations = sqlx::migrate!();
    migrations.run_to(6, &db).await.unwrap();
    let held = held_seat(&db).await;
    // Use the previous schema's write shape before applying the expansion (L20).
    let order_id: i64 = sqlx::query_scalar(
        "INSERT INTO orders (hold_id, customer_id, request_key)
         VALUES ($1, 'customer-1', 'legacy-key') RETURNING id",
    )
    .bind(hold_number(&held))
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO start_payment_tasks (order_id) VALUES ($1)")
        .bind(order_id)
        .execute(&db)
        .await
        .unwrap();

    migrations.run(&db).await.unwrap();
    let original: Option<String> =
        sqlx::query_scalar("SELECT correlation_id FROM start_payment_tasks WHERE order_id = $1")
            .bind(order_id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(original, None);
}
