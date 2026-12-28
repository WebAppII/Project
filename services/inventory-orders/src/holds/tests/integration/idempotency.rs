//! Hold replay, key expiry and concurrent retries on PostgreSQL (L11, L19, L22).

use crate::service::ServiceError;
use crate::test_support::{database, held_seat, hold, open_inventory, provisioned, seat};

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_retried_with_the_same_key_returns_the_stored_hold() {
    // Arrange
    let (_container, db) = database().await;
    let first = held_seat(&db).await;

    // Act
    let retry = hold(&db, "session-main", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap();

    // Assert
    assert_eq!(retry, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_identical_retry_with_reordered_seats_returns_the_original_hold() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(2)).await;
    let first = hold(
        &db,
        "session-main",
        "customer-1",
        "same-key",
        &[seat(2), seat(1)],
    )
    .await
    .unwrap();

    // Act
    let replay = hold(
        &db,
        "session-main",
        "customer-1",
        "same-key",
        &[seat(1), seat(2)],
    )
    .await
    .unwrap();

    // Assert
    assert_eq!(replay, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_hold_key_can_be_reused() {
    // Arrange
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

    // Act
    let second = hold(&db, "session-main", "customer-1", "hold-key", &[seat(2)])
        .await
        .unwrap();

    // Assert
    assert_ne!(second["holdId"], first["holdId"]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_key_reused_for_other_seats_is_refused() {
    // Arrange
    let (_container, db) = database().await;
    held_seat(&db).await;

    // Act
    let outcome = hold(&db, "session-main", "customer-1", "hold-key", &[seat(2)]).await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::HoldKeyReused)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_whose_key_is_being_processed_is_in_progress() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;

    // Simulate an in-flight request with the same session, customer and key (L19).
    let mut in_flight = db.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 6830))")
        .bind("session-main:customer-1:busy-key")
        .execute(&mut *in_flight)
        .await
        .unwrap();

    // Act
    let outcome = hold(&db, "session-main", "customer-1", "busy-key", &[seat(1)]).await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::HoldInProgress)));
    in_flight.rollback().await.unwrap();
}
