//! Concurrent hold conversion and in-flight request keys on PostgreSQL (L19, L22).

use crate::service::ServiceError;
use crate::test_support::{database, held_seat, hold_number, order_of};

#[tokio::test]
#[ignore = "requires Docker"]
async fn concurrent_orders_convert_the_same_hold_only_once() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;

    // Distinct keys make both requests compete for the hold (L11, L19).
    let outcomes = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(
            order_of(&db, &held, "first-key"),
            order_of(&db, &held, "second-key")
        )
    })
    .await
    .expect("both conversion attempts must finish");

    let winner = match outcomes {
        (Ok(id), Err(ServiceError::HoldInactive)) | (Err(ServiceError::HoldInactive), Ok(id)) => id,
        other => panic!("expected one order and one inactive hold, got {other:?}"),
    };

    // Act
    let orders: Vec<i64> = sqlx::query_scalar("SELECT id FROM orders WHERE hold_id = $1")
        .bind(hold_number(&held))
        .fetch_all(&db)
        .await
        .unwrap();

    // Assert
    assert_eq!(orders, [winner]);
    let tasks: Vec<i64> = sqlx::query_scalar("SELECT order_id FROM start_payment_tasks")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(tasks, [winner]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_whose_key_is_being_processed_is_in_progress() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let mut in_flight = db.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 6831))")
        .bind("customer-1:busy-order")
        .execute(&mut *in_flight)
        .await
        .unwrap();

    // Act
    let outcome = order_of(&db, &held, "busy-order").await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::OrderInProgress)));
    in_flight.rollback().await.unwrap();
}
