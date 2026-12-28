//! Protected routes reject missing or invalid tokens and incorrect roles (L24).
//! Feature contract tests cover successful requests with the intended role.

use crate::test_support::{Client, HOLD_KEY, client, json_of, unreachable_database};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::json;
use tower::ServiceExt;

/// Lists the routes tested with missing, invalid, and wrong-role tokens (L24).
/// Update this list when adding a protected route.
fn protected_routes(client: &Client) -> Vec<(&'static str, &'static str, String)> {
    let organiser = crate::auth::tests::organiser_token();
    vec![
        (
            "PUT",
            "/internal/sessions/s1/inventory",
            client.customer.clone(),
        ),
        ("POST", "/sessions/s1/holds", organiser.clone()),
        ("GET", "/holds/hold_1", organiser.clone()),
        ("DELETE", "/holds/hold_1", organiser.clone()),
        ("GET", "/orders", organiser.clone()),
        ("POST", "/orders", organiser.clone()),
        ("GET", "/orders/ord_1", organiser.clone()),
        ("GET", "/orders/ord_1/cancellation", organiser),
        (
            "GET",
            "/organiser/sessions/s1/sales-summary",
            client.customer.clone(),
        ),
        (
            "GET",
            "/internal/orders/ord_1/ticket-context?customerId=customer-1",
            client.customer.clone(),
        ),
    ]
}

#[tokio::test]
async fn every_protected_route_refuses_a_request_without_a_token_with_401() {
    // Arrange
    let client = client(unreachable_database()).await;

    for (method, uri, _) in protected_routes(&client) {
        // Act
        let response = client
            .send(method, uri, None, Some(HOLD_KEY), Some(json!({})))
            .await;

        // Assert
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {uri}"
        );
        assert!(
            response.headers().contains_key("www-authenticate"),
            "{method} {uri}"
        );
        assert_eq!(
            json_of(response).await["code"],
            "unauthorized",
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn a_protected_route_rejects_an_unsupported_api_version_before_authentication() {
    // Arrange
    let client = client(unreachable_database()).await;
    let request = Request::builder()
        .uri("/holds/hold_1")
        .header("x-api-version", "2.0")
        .body(Body::empty())
        .unwrap();

    // Act
    let response = client.app.oneshot(request).await.unwrap();

    // Assert
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "unsupported_api_version");
}

#[tokio::test]
async fn every_protected_route_refuses_an_invalid_token_with_401() {
    // Arrange
    let client = client(unreachable_database()).await;

    for (method, uri, _) in protected_routes(&client) {
        // Act
        let response = client
            .send(
                method,
                uri,
                Some("not-a-jwt"),
                Some(HOLD_KEY),
                Some(json!({})),
            )
            .await;

        // Assert
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {uri}"
        );
        assert_eq!(
            json_of(response).await["code"],
            "unauthorized",
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn every_protected_route_refuses_a_token_without_the_required_role_with_403() {
    // Arrange
    let client = client(unreachable_database()).await;

    for (method, uri, wrong_role) in protected_routes(&client) {
        // Act
        let response = client
            .send(
                method,
                uri,
                Some(&wrong_role),
                Some(HOLD_KEY),
                Some(json!({})),
            )
            .await;

        // Assert
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(
            json_of(response).await["code"],
            "forbidden",
            "{method} {uri}"
        );
    }
}
