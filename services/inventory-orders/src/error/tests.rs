use super::*;
use axum::{
    Router,
    body::Body,
    extract::{DefaultBodyLimit, rejection::JsonRejection},
    http::Request,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;
use tower::ServiceExt;

async fn seat_taken() -> Problem {
    Problem::from(ServiceError::SeatAlreadyReserved)
}

async fn no_token() -> Problem {
    Problem::new(&UNAUTHORIZED, "Invalid or missing bearer token")
}

async fn invalid_token() -> crate::auth::AuthError {
    crate::auth::AuthError::InvalidToken
}

async fn wrong_role() -> crate::auth::AuthError {
    crate::auth::AuthError::Forbidden("Missing customer role")
}

#[derive(Deserialize)]
struct RequiredBody {
    value: u8,
}

async fn parse_body(
    payload: std::result::Result<Json<RequiredBody>, JsonRejection>,
) -> Result<StatusCode> {
    let body = crate::http::extract::body(payload)?;
    let _value = body.value;
    Ok(StatusCode::NO_CONTENT)
}

async fn missing_token() -> crate::auth::AuthError {
    crate::auth::AuthError::MissingToken
}

fn app() -> Router {
    Router::new()
        .route("/seat", get(seat_taken))
        .route("/auth", get(no_token))
        .route("/auth/missing", get(missing_token))
        .route("/auth/invalid", get(invalid_token))
        .route("/auth/role", get(wrong_role))
        .route("/parse", post(parse_body))
        .fallback(route_not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(axum::middleware::from_fn(render_problems))
}

async fn call(method: &str, path: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = app()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, serde_json::from_slice(&bytes).unwrap())
}

/// A domain conflict carries its own type, title and stable code, not a generic CONFLICT.
#[tokio::test]
async fn domain_failure_is_rendered_with_its_own_class() {
    let (status, headers, body) = call("GET", "/seat").await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert_eq!(
        body["type"],
        "https://api.example.com/problems/seat-already-reserved"
    );
    assert_eq!(body["title"], "Seat already reserved");
    assert_eq!(body["status"], 409);
    assert_eq!(body["code"], "seat_already_reserved");
    assert_eq!(body["instance"], "/seat");
}

/// Distinct 409 causes are distinguishable by code.
#[test]
fn conflicts_have_distinct_codes() {
    let codes = [
        ServiceError::SeatAlreadyReserved,
        ServiceError::CustomerHoldLimitExceeded,
        ServiceError::HoldInProgress,
        ServiceError::HoldInactive,
    ]
    .map(|error| Problem::from(error).class.code);

    assert_eq!(
        codes,
        [
            "seat_already_reserved",
            "customer_hold_limit_exceeded",
            "idempotency_key_in_progress",
            "hold_inactive"
        ]
    );
}

/// A 401 includes the Bearer challenge.
#[tokio::test]
async fn unauthorized_includes_bearer_challenge() {
    let (status, headers, body) = call("GET", "/auth").await;

    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(body["code"], "unauthorized");
}

/// RFC 6750 §3.1: no error code without credentials, invalid_token and insufficient_scope otherwise.
#[tokio::test]
async fn auth_failures_carry_rfc6750_challenges() {
    let (status, headers, body) = call("GET", "/auth/missing").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(body["code"], "unauthorized");

    let (status, headers, body) = call("GET", "/auth/invalid").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let challenge = headers[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(
        challenge.starts_with(r#"Bearer error="invalid_token""#),
        "{challenge}"
    );
    assert_eq!(body["code"], "unauthorized");

    let (status, headers, body) = call("GET", "/auth/role").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let challenge = headers[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(
        challenge.starts_with(r#"Bearer error="insufficient_scope""#),
        "{challenge}"
    );
    assert_eq!(body["code"], "forbidden");
    assert_eq!(body["detail"], "Missing customer role");
}

/// Unknown paths and unsupported methods use the same format.
#[tokio::test]
async fn router_fallbacks_are_problem_documents() {
    let (status, _, body) = call("GET", "/missing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");

    let (status, headers, body) = call("POST", "/seat").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let allow = headers[header::ALLOW].to_str().unwrap();
    assert!(allow.split(',').any(|method| method.trim() == "GET"));
    assert_eq!(body["code"], "method_not_allowed");
}

#[test]
fn every_service_error_maps_to_its_problem_class() {
    let cases = [
        (ServiceError::InvalidSeatSelection, "validation_failed"),
        (ServiceError::HoldInProgress, "idempotency_key_in_progress"),
        (ServiceError::InventoryNotFound, "inventory_not_found"),
        (ServiceError::HoldKeyReused, "idempotency_key_reused"),
        (ServiceError::SalesClosed, "sales_closed"),
        (ServiceError::SeatAlreadyReserved, "seat_already_reserved"),
        (
            ServiceError::CustomerHoldLimitExceeded,
            "customer_hold_limit_exceeded",
        ),
        (ServiceError::SeatNotFound, "seat_not_found"),
        (ServiceError::OrderInProgress, "idempotency_key_in_progress"),
        (ServiceError::OrderKeyReused, "idempotency_key_reused"),
        (ServiceError::HoldNotFound, "hold_not_found"),
        (ServiceError::HoldInactive, "hold_inactive"),
        (
            ServiceError::from(sqlx::Error::RowNotFound),
            "internal_error",
        ),
        (
            ServiceError::from(sqlx::Error::PoolTimedOut),
            "service_overloaded",
        ),
    ];

    for (error, expected) in cases {
        assert_eq!(Problem::from(error).class.code, expected);
    }
}

fn json_app() -> Router {
    Router::new()
        .route("/", post(parse_body))
        .layer(DefaultBodyLimit::max(16))
        .layer(axum::middleware::from_fn(render_problems))
}

async fn json_call(content_type: &str, body: &str) -> (StatusCode, Value) {
    let response = json_app()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/")
                .header(header::CONTENT_TYPE, content_type)
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn json_rejections_have_distinct_problem_classes() {
    let (status, body) = json_call("text/plain", r#"{"value":1}"#).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["code"], "unsupported_media_type");

    let (status, body) = json_call("application/json", r#"{"value":12345678901234567890}"#).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "content_too_large");

    let (status, body) = json_call("application/json", r#"{"other":1}"#).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "malformed_request");

    let (status, body) = json_call("application/json", "{").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "malformed_request");
}

#[test]
fn panic_payloads_are_redacted_into_internal_errors() {
    for panic in [
        Box::new("string panic") as Box<dyn std::any::Any + Send>,
        Box::new(String::from("owned panic")),
        Box::new(17_u8),
    ] {
        let response = panic_to_problem(panic);
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            response.extensions().get::<Problem>().unwrap().class.code,
            "internal_error"
        );
    }
}

async fn quick() -> &'static str {
    "ok"
}

async fn slow() -> &'static str {
    tokio::time::sleep(Duration::from_millis(30)).await;
    "late"
}

async fn request_with_timeout(path: &str, budget: Duration) -> StatusCode {
    Router::new()
        .route("/quick", get(quick))
        .route("/slow", get(slow))
        .layer(axum::middleware::from_fn_with_state(
            budget,
            enforce_timeout,
        ))
        .layer(axum::middleware::from_fn(render_problems))
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .status()
}

#[tokio::test(start_paused = true)]
async fn timeout_middleware_passes_fast_responses_and_cancels_slow_ones() {
    assert_eq!(
        request_with_timeout("/quick", Duration::from_secs(1)).await,
        StatusCode::OK
    );
    assert_eq!(
        request_with_timeout("/slow", Duration::from_millis(1)).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test]
async fn problem_renderer_leaves_success_responses_untouched() {
    let response = Router::new()
        .route("/ok", get(|| async { "ok" }))
        .layer(axum::middleware::from_fn(render_problems))
        .oneshot(Request::builder().uri("/ok").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn successful_json_body_is_parsed_and_fast_responses_pass_timeouts() {
    let response = app()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/parse")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"value":1}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        request_with_timeout("/slow", Duration::from_secs(1)).await,
        StatusCode::OK
    );
    assert!(response.extensions().get::<Problem>().is_none());
}
