//! Cancellation persistence and ownership checks against PostgreSQL (L22, L24).

use crate::cancellations::service::get_visible_cancellation;
use crate::domain::{CancellationState, CustomerId, OrderId, ReadScope};
use crate::test_support::{database, held_seat, order_of};
use sqlx::PgPool;

// -----------------------------------------------------------------------------
// Shared fixtures
// -----------------------------------------------------------------------------

/// Create an order owned by customer-1.
pub(super) async fn create_order(db: &PgPool) -> OrderId {
    let held = held_seat(db).await;
    let id = order_of(db, &held, "order-key").await.unwrap();

    OrderId::new(id).unwrap()
}

/// Insert a cancellation independently of the future payment saga.
pub(super) async fn insert_cancellation(db: &PgPool, order: OrderId) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO order_cancellations (
            order_id,
            requested_by,
            reason,
            correlation_id
        )
        VALUES ($1, $2, $3, $4)
        RETURNING id",
    )
    .bind(order.number())
    .bind("customer-1")
    .bind("I can no longer attend.")
    .bind("test-cancellation-request")
    .fetch_one(db)
    .await
    .unwrap()
}

// -----------------------------------------------------------------------------
// Cancellation visibility (L24)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn the_order_owner_can_read_the_cancellation() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    let id = insert_cancellation(&db, order).await;

    let scope = ReadScope::Own(CustomerId::new("customer-1").unwrap());

    // Act
    let result = get_visible_cancellation(&db, order, &scope)
        .await
        .unwrap()
        .unwrap();

    // Assert
    assert_eq!(result.cancellation_id.number(), id);
    assert_eq!(result.order_id, order);
    assert_eq!(result.reason, "I can no longer attend.");
    assert_eq!(result.state, CancellationState::Requested);
    assert!(!result.seats_released);
    assert_eq!(result.created_at, result.updated_at);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn another_customer_cannot_read_the_cancellation() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    insert_cancellation(&db, order).await;

    let scope = ReadScope::Own(CustomerId::new("customer-2").unwrap());

    // Act
    let result = get_visible_cancellation(&db, order, &scope).await.unwrap();

    // Assert
    assert!(result.is_none());
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_administrator_can_read_any_cancellation() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    insert_cancellation(&db, order).await;

    // Act
    let result = get_visible_cancellation(&db, order, &ReadScope::All)
        .await
        .unwrap()
        .unwrap();

    // Assert
    assert_eq!(result.order_id, order);
    assert_eq!(result.state, CancellationState::Requested);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_without_a_cancellation_returns_none() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;

    // Act
    let result = get_visible_cancellation(&db, order, &ReadScope::All)
        .await
        .unwrap();

    // Assert
    assert!(result.is_none());
}

// -----------------------------------------------------------------------------
// Database integrity constraints (L19)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_cannot_have_two_cancellations() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    insert_cancellation(&db, order).await;

    // Act
    let result = sqlx::query(
        "INSERT INTO order_cancellations (
            order_id,
            requested_by,
            reason,
            correlation_id
        )
        VALUES ($1, $2, $3, $4)",
    )
    .bind(order.number())
    .bind("customer-1")
    .bind("Another cancellation")
    .bind("another-request")
    .execute(&db)
    .await;

    let error = result.unwrap_err();

    // Assert
    assert!(
        error
            .as_database_error()
            .is_some_and(|error| error.is_unique_violation())
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn seats_cannot_be_released_before_completion() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    let id = insert_cancellation(&db, order).await;

    // Act
    let result = sqlx::query(
        "UPDATE order_cancellations
         SET seats_released = true
         WHERE id = $1",
    )
    .bind(id)
    .execute(&db)
    .await;

    let error = result.unwrap_err();

    // Assert
    assert!(
        error
            .as_database_error()
            .is_some_and(|error| error.is_check_violation())
    );
}
