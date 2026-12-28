//! Sales summary HTTP contracts via oneshot (L21, L22, L24).

use crate::auth::tests::{admin_token, organiser_token};
use crate::test_support::{client, database, json_of, open_inventory};
use axum::http::{StatusCode, header};
use serde_json::json;

const SUMMARY_URI: &str = "/organiser/sessions/s1/sales-summary";

// -----------------------------------------------------------------------------
// Successful requests
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn the_organiser_can_read_their_session_sales_summary() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let response = client.provision("s1", open_inventory(3)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::CREATED);

    let token = organiser_token();
    let response = client.get(SUMMARY_URI, Some(&token)).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");

    let body = json_of(response).await;

    assert_eq!(body["sessionId"], "s1");
    assert_eq!(body["freeSeats"], 3);
    assert_eq!(body["heldSeats"], 0);
    assert_eq!(body["soldSeats"], 0);
    assert_eq!(
        body["grossSales"],
        json!({
            "amount": "0.00",
            "currency": "EUR"
        })
    );

    let as_of = body["asOf"].as_str().unwrap();
    assert!(chrono::DateTime::parse_from_rfc3339(as_of).is_ok());
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_administrator_can_read_any_session_sales_summary() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let response = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::CREATED);

    let token = admin_token();
    let response = client.get(SUMMARY_URI, Some(&token)).await;

    assert_eq!(response.status(), StatusCode::OK);

    let body = json_of(response).await;

    assert_eq!(body["sessionId"], "s1");
    assert_eq!(body["freeSeats"], 2);
    assert_eq!(body["heldSeats"], 0);
    assert_eq!(body["soldSeats"], 0);
}

// -----------------------------------------------------------------------------
// Session visibility (L24)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn another_organisers_session_returns_404() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    let mut inventory = open_inventory(2);
    inventory["organiserId"] = json!("organiser-2");

    // Act
    let response = client.provision("s1", inventory).await;

    // Assert
    assert_eq!(response.status(), StatusCode::CREATED);

    let token = organiser_token();
    let response = client.get(SUMMARY_URI, Some(&token)).await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let body = json_of(response).await;

    assert_eq!(body["status"], 404);
    assert_eq!(body["instance"], SUMMARY_URI);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_missing_session_returns_404() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    let token = organiser_token();

    // Act
    let response = client.get(SUMMARY_URI, Some(&token)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let body = json_of(response).await;

    assert_eq!(body["status"], 404);
    assert_eq!(body["instance"], SUMMARY_URI);
}
