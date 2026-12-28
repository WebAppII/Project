//! Cancellation HTTP contracts exercised through Tower oneshot (L21, L22).

use super::db::{create_order, insert_cancellation};
use crate::auth::tests::admin_token;
use crate::test_support::{client, database, json_of, unreachable_database};
use axum::http::{StatusCode, header};

// -----------------------------------------------------------------------------
// Cancellation retrieval
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn the_order_owner_can_retrieve_cancellation_progress() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    let cancellation_id = insert_cancellation(&db, order).await;
    let client = client(db).await;

    let uri = format!("/orders/{order}/cancellation");

    // Act
    let response = client.get(&uri, Some(&client.customer)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");

    let body = json_of(response).await;

    assert_eq!(body["cancellationId"], format!("can_{cancellation_id}"));
    assert_eq!(body["orderId"], order.to_string());
    assert_eq!(body["reason"], "I can no longer attend.");
    assert_eq!(body["state"], "REQUESTED");
    assert_eq!(body["seatsReleased"], false);

    for field in ["createdAt", "updatedAt"] {
        let timestamp = body[field].as_str().unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(timestamp).is_ok());
    }

    // Internal persistence and tracing details stay private.
    assert!(body.get("requestedBy").is_none());
    assert!(body.get("correlationId").is_none());
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_administrator_can_retrieve_cancellation_progress() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    insert_cancellation(&db, order).await;

    let client = client(db).await;
    let token = admin_token();

    let uri = format!("/orders/{order}/cancellation");

    // Act
    let response = client.get(&uri, Some(&token)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);

    let body = json_of(response).await;

    assert_eq!(body["orderId"], order.to_string());
    assert_eq!(body["state"], "REQUESTED");
}

// -----------------------------------------------------------------------------
// Ownership and missing resources (L13, L24)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn another_customers_cancellation_returns_404() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    insert_cancellation(&db, order).await;

    let client = client(db).await;
    let uri = format!("/orders/{order}/cancellation");

    // Act
    let response = client.get(&uri, Some(&client.other_customer)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let body = json_of(response).await;

    assert_eq!(body["code"], "cancellation_not_found");
    assert_eq!(body["instance"], uri);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_without_a_cancellation_returns_404() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    let client = client(db).await;

    let uri = format!("/orders/{order}/cancellation");

    // Act
    let response = client.get(&uri, Some(&client.customer)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let body = json_of(response).await;

    assert_eq!(body["code"], "cancellation_not_found");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_missing_order_returns_404() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let response = client
        .get("/orders/ord_999/cancellation", Some(&client.customer))
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let body = json_of(response).await;

    assert_eq!(body["code"], "cancellation_not_found");
}

#[tokio::test]
async fn an_invalid_order_identifier_returns_404() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client
        .get("/orders/invalid/cancellation", Some(&client.customer))
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let body = json_of(response).await;

    assert_eq!(body["code"], "cancellation_not_found");
}

// -----------------------------------------------------------------------------
// Cancellation progress
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn the_response_reflects_the_current_cancellation_state() {
    // Arrange
    let (_container, db) = database().await;

    let order = create_order(&db).await;
    let id = insert_cancellation(&db, order).await;

    let client = client(db.clone()).await;
    let uri = format!("/orders/{order}/cancellation");

    // Exercise stored representations independently of saga execution.

    for (state, released) in [
        ("REQUESTED", false),
        ("WAITING_PAYMENT_RESOLUTION", false),
        ("REFUND_PENDING", false),
        ("WAITING_TICKET_REVOCATION", false),
        ("FAILED", false),
        ("COMPLETED", true),
    ] {
        sqlx::query(
            "UPDATE order_cancellations
             SET state = $1,
                 seats_released = $2,
                 updated_at = clock_timestamp()
             WHERE id = $3",
        )
        .bind(state)
        .bind(released)
        .bind(id)
        .execute(&db)
        .await
        .unwrap();

        // Act
        let response = client.get(&uri, Some(&client.customer)).await;

        // Assert
        assert_eq!(response.status(), StatusCode::OK);

        let body = json_of(response).await;

        assert_eq!(body["state"], state);
        assert_eq!(body["seatsReleased"], released);
    }
}
