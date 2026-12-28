//! Order replay, key expiry and cleanup on PostgreSQL (L11, L22).

use crate::service::ServiceError;
use crate::store;
use crate::test_support::{database, held_seat, hold, hold_number, order_of, seat};

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_retried_with_the_same_key_returns_the_same_order() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let first = order_of(&db, &held, "order-key").await.unwrap();

    // Act
    let retry = order_of(&db, &held, "order-key").await.unwrap();

    // Assert
    assert_eq!(retry, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_key_reused_for_another_hold_is_refused() {
    // Arrange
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

    // Act
    let outcome = order_of(&db, &other, "order-key").await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::OrderKeyReused)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_order_key_can_be_reused() {
    // Arrange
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

    // Act
    let second_order = order_of(&db, &second_hold, "order-key").await.unwrap();

    // Assert
    assert_ne!(first_order, second_order);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn purging_expired_keys_preserves_holds_orders_and_valid_keys() {
    // Arrange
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

    // Act
    let remaining_order_keys: Vec<String> =
        sqlx::query_scalar("SELECT request_key FROM order_idempotency")
            .fetch_all(&db)
            .await
            .unwrap();

    // Assert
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
