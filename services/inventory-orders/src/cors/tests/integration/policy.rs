//! CORS policy checks using in-process HTTP requests (L13, L21, L24).
//! Router tests cover the interaction with authentication.

use crate::config::CorsConfig;
use crate::cors::layer;
use axum::{
    Router,
    body::Body,
    http::{HeaderValue, Request, StatusCode, header},
    response::Response,
    routing::get,
};
use std::{collections::BTreeSet, time::Duration};
use tower::ServiceExt;

const ORIGIN: &str = "https://app.example.com";

// -----------------------------------------------------------------------------
// In-process requests
// -----------------------------------------------------------------------------

fn app(origin: &str) -> Router {
    let policy = layer(&CorsConfig {
        allowed_origins: vec![origin.to_owned()],
        max_age: Duration::from_secs(17),
    })
    .unwrap();
    Router::new()
        .route("/", get(|| async { "ok" }))
        .layer(policy)
}

async fn preflight() -> Response {
    let req = Request::builder()
        .method("OPTIONS")
        .uri("/")
        .header(header::ORIGIN, ORIGIN)
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
        .header(
            header::ACCESS_CONTROL_REQUEST_HEADERS,
            "authorization,x-request-id",
        )
        .body(Body::empty())
        .unwrap();
    app(ORIGIN).oneshot(req).await.unwrap()
}

async fn fetch(allowed: &str, origin: &str) -> Response {
    let req = Request::builder()
        .uri("/")
        .header(header::ORIGIN, origin)
        .body(Body::empty())
        .unwrap();
    app(allowed).oneshot(req).await.unwrap()
}

fn tokens(value: &HeaderValue) -> BTreeSet<&str> {
    value.to_str().unwrap().split(',').map(str::trim).collect()
}

#[tokio::test]
async fn allowed_origin_receives_cors_headers() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch(ORIGIN, ORIGIN).await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        ORIGIN
    );
}

#[tokio::test]
async fn exact_localhost_origin_is_allowed() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch("http://localhost:3000", "http://localhost:3000").await;

    // Assert
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        "http://localhost:3000"
    );
}

#[tokio::test]
async fn missing_port_does_not_match_the_allowed_origin() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch("http://localhost:3000", "http://localhost").await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
}

#[tokio::test]
async fn different_port_does_not_match_the_allowed_origin() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch("http://localhost:3000", "http://localhost:3001").await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
}

#[tokio::test]
async fn different_host_does_not_match_the_allowed_origin() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch("http://localhost:3000", "http://localhost.evil.com:3000").await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
}

#[tokio::test]
async fn different_scheme_does_not_match_the_allowed_origin() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch("http://localhost:3000", "https://localhost:3000").await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
}

#[tokio::test]
async fn extra_port_does_not_match_the_allowed_origin() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch("https://app.example.com", "https://app.example.com:8443").await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
}

// -----------------------------------------------------------------------------
// Preflight and response headers (L13, L24)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn preflight_returns_the_configured_max_age() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = preflight().await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        ORIGIN
    );
    assert_eq!(response.headers()[header::ACCESS_CONTROL_MAX_AGE], "17");
}

#[tokio::test]
async fn preflight_lists_only_the_configured_methods() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = preflight().await;

    // Assert
    assert_eq!(
        tokens(&response.headers()[header::ACCESS_CONTROL_ALLOW_METHODS]),
        BTreeSet::from(["DELETE", "GET", "POST", "PUT"])
    );
}

#[tokio::test]
async fn preflight_lists_the_allowed_request_headers() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = preflight().await;

    // Assert
    assert_eq!(
        tokens(&response.headers()[header::ACCESS_CONTROL_ALLOW_HEADERS]),
        BTreeSet::from([
            "accept",
            "content-type",
            "authorization",
            "if-match",
            "if-none-match",
            "x-api-version",
            "idempotency-key",
            "x-request-id"
        ])
    );
}

#[tokio::test]
async fn browser_can_read_the_configured_response_headers() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch(ORIGIN, ORIGIN).await;

    // Assert
    assert_eq!(
        tokens(&response.headers()[header::ACCESS_CONTROL_EXPOSE_HEADERS]),
        BTreeSet::from(["etag", "location", "retry-after", "x-request-id"])
    );
}

#[tokio::test]
async fn cross_origin_credentials_are_disabled() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = fetch(ORIGIN, ORIGIN).await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
    );
}
