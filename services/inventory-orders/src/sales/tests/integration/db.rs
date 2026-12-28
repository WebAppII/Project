//! Sales summary aggregation against PostgreSQL (L17, L22).

use crate::domain::SessionId;
use crate::sales::service::{SalesScope, SalesSummary, get_sales_summary};
use crate::test_support::{database, hold, open_inventory, order_of, provisioned, seat};
use sqlx::PgPool;

// -----------------------------------------------------------------------------
// Shared fixtures
// -----------------------------------------------------------------------------

async fn summary(db: &PgPool) -> SalesSummary {
    let session = SessionId::new("s1").unwrap();
    let scope = SalesScope::Organiser("organiser-1".to_owned());

    get_sales_summary(db, &session, &scope)
        .await
        .unwrap()
        .unwrap()
}

/// Simulates a confirmed payment until the payment saga is available.
async fn mark_paid(db: &PgPool, order_id: i64) {
    let result = sqlx::query(
        "UPDATE orders
         SET response = jsonb_set(
             response,
             '{state}',
             to_jsonb('PAID'::text)
         )
         WHERE id = $1",
    )
    .bind(order_id)
    .execute(db)
    .await
    .unwrap();

    assert_eq!(result.rows_affected(), 1);
}

// -----------------------------------------------------------------------------
// Seat availability
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn all_seats_are_free_before_any_reservation() {
    // Arrange
    let (_container, db) = database().await;

    provisioned(&db, "s1", &open_inventory(5)).await;

    // Act
    let result = summary(&db).await;

    // Assert
    assert_eq!(result.free_seats, 5);
    assert_eq!(result.held_seats, 0);
    assert_eq!(result.sold_seats, 0);
    assert_eq!(result.gross_sales.cents(), 0);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn active_holds_reduce_available_seats_without_generating_sales() {
    // Arrange
    let (_container, db) = database().await;

    provisioned(&db, "s1", &open_inventory(5)).await;

    hold(&db, "s1", "customer-1", "hold-key", &[seat(1), seat(2)])
        .await
        .unwrap();

    // Act
    let result = summary(&db).await;

    // Assert
    assert_eq!(result.free_seats, 3);
    assert_eq!(result.held_seats, 2);
    assert_eq!(result.sold_seats, 0);
    assert_eq!(result.gross_sales.cents(), 0);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn expired_claims_are_counted_as_free_seats() {
    // Arrange
    let (_container, db) = database().await;

    provisioned(&db, "s1", &open_inventory(3)).await;

    hold(&db, "s1", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap();

    // Simulate expiry without waiting for the reservation deadline.
    sqlx::query(
        "UPDATE seat_claims
         SET expires_at = now() - interval '1 minute'
         WHERE session_id = $1",
    )
    .bind("s1")
    .execute(&db)
    .await
    .unwrap();

    // Act
    let result = summary(&db).await;

    // Assert
    assert_eq!(result.free_seats, 3);
    assert_eq!(result.held_seats, 0);
    assert_eq!(result.sold_seats, 0);
    assert_eq!(result.gross_sales.cents(), 0);
}

// -----------------------------------------------------------------------------
// Orders and gross sales
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn pending_payment_orders_keep_seats_reserved_without_generating_sales() {
    // Arrange
    let (_container, db) = database().await;

    provisioned(&db, "s1", &open_inventory(3)).await;

    let held = hold(&db, "s1", "customer-1", "hold-key", &[seat(1), seat(2)])
        .await
        .unwrap();

    order_of(&db, &held, "order-key").await.unwrap();

    // Act
    let result = summary(&db).await;

    // Assert
    assert_eq!(result.free_seats, 1);
    assert_eq!(result.held_seats, 2);
    assert_eq!(result.sold_seats, 0);
    assert_eq!(result.gross_sales.cents(), 0);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_paid_order_contributes_its_total_only_once() {
    // Arrange
    let (_container, db) = database().await;

    provisioned(&db, "s1", &open_inventory(5)).await;

    let held = hold(&db, "s1", "customer-1", "hold-key", &[seat(1), seat(2)])
        .await
        .unwrap();

    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    mark_paid(&db, order_id).await;

    // Act
    let result = summary(&db).await;

    // Assert
    assert_eq!(result.free_seats, 3);
    assert_eq!(result.held_seats, 0);
    assert_eq!(result.sold_seats, 2);

    // Two seats at EUR 12.00 each produce one EUR 24.00 order.
    assert_eq!(result.gross_sales.cents(), 2400);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn free_held_and_sold_seats_cover_the_entire_inventory() {
    // Arrange
    let (_container, db) = database().await;

    provisioned(&db, "s1", &open_inventory(6)).await;

    let held = hold(&db, "s1", "customer-1", "hold-key-1", &[seat(1), seat(2)])
        .await
        .unwrap();

    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    mark_paid(&db, order_id).await;

    hold(&db, "s1", "customer-2", "hold-key-2", &[seat(3)])
        .await
        .unwrap();

    // Act
    let result = summary(&db).await;

    // Assert
    assert_eq!(result.free_seats, 3);
    assert_eq!(result.held_seats, 1);
    assert_eq!(result.sold_seats, 2);
    assert_eq!(result.gross_sales.cents(), 2400);

    assert_eq!(result.free_seats + result.held_seats + result.sold_seats, 6);
}

// -----------------------------------------------------------------------------
// Session isolation
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn sales_from_another_session_are_excluded() {
    // Arrange
    let (_container, db) = database().await;

    provisioned(&db, "s1", &open_inventory(3)).await;
    provisioned(&db, "s2", &open_inventory(3)).await;

    let held = hold(&db, "s2", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap();

    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    mark_paid(&db, order_id).await;

    // Act
    let result = summary(&db).await;

    // Assert
    assert_eq!(result.free_seats, 3);
    assert_eq!(result.held_seats, 0);
    assert_eq!(result.sold_seats, 0);
    assert_eq!(result.gross_sales.cents(), 0);
}
