//! Panic handling and request timeouts with a paused clock (L13, L21).

use crate::error::{Problem, enforce_timeout, panic_to_problem, render_problems};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    routing::get,
};
use std::time::Duration;
use tower::ServiceExt;
use tower_http::catch_panic::CatchPanicLayer;

#[test]
fn panic_payload_types_map_to_internal_error() {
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

#[tokio::test]
async fn panic_details_are_absent_from_the_http_response() {
    async fn failing_handler() -> StatusCode {
        panic!("private-panic-marker");
    }

    let app = Router::new()
        .route("/", get(failing_handler))
        .layer(CatchPanicLayer::custom(panic_to_problem))
        .layer(axum::middleware::from_fn(render_problems));

    let response = app.oneshot(Request::new(Body::empty())).await.unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
    let body = crate::test_support::json_of(response).await;
    assert_eq!(body["code"], "internal_error");
    assert_eq!(body["detail"], "An unexpected internal error occurred");
    assert!(!body.to_string().contains("private-panic-marker"));
}

async fn quick() -> &'static str {
    "ok"
}

async fn slow() -> &'static str {
    tokio::time::sleep(Duration::from_millis(30)).await;
    "late"
}

async fn request_with_timeout(path: &str, budget: Duration) -> axum::response::Response {
    let app = Router::new()
        .route("/quick", get(quick))
        .route("/slow", get(slow))
        .layer(axum::middleware::from_fn_with_state(
            budget,
            enforce_timeout,
        ))
        .layer(axum::middleware::from_fn(render_problems));
    let req = Request::builder()
        .uri(path)
        .header("x-request-id", "req-timeout")
        .body(Body::empty())
        .unwrap();
    crate::request_id::with_correlation(app)
        .oneshot(req)
        .await
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn immediate_response_passes_through_the_timeout_layer() {
    let response = request_with_timeout("/quick", Duration::from_secs(1)).await;

    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn delayed_response_within_the_budget_succeeds() {
    let response = request_with_timeout("/slow", Duration::from_secs(1)).await;

    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn exceeded_budget_returns_a_correlated_503_problem() {
    let response = request_with_timeout("/slow", Duration::from_millis(1)).await;

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
    assert_eq!(response.headers()["x-request-id"], "req-timeout");
    let body = crate::test_support::json_of(response).await;
    assert_eq!(body["status"], 503);
    assert_eq!(body["code"], "request_timeout");
    assert_eq!(body["requestId"], "req-timeout");
}
