//! One correlated error event per rendered 503 response (L13).

use crate::error::*;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
    routing::get,
};
use serde_json::Value;
use tower::ServiceExt;

async fn check_unavailable(problem: Problem, expected_code: &str) {
    use crate::{
        logging::{LogFormat, levels, subscriber},
        test_support::{LogBuffer, isolate_tracing},
    };
    use tracing::instrument::WithSubscriber;

    let _guard = isolate_tracing();
    let output = LogBuffer::default();
    let writer = output.clone();
    let logger = subscriber(LogFormat::Json, levels("error").unwrap(), move || {
        writer.clone()
    });
    let app = Router::new()
        .route("/", get(move || async move { problem }))
        .layer(axum::middleware::from_fn(render_problems));
    let app = crate::request_id::with_correlation(app);
    let req = Request::builder()
        .uri("/")
        .header("x-request-id", "req-503")
        .body(Body::empty())
        .unwrap();

    let response = app.oneshot(req).with_subscriber(logger).await.unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()["x-request-id"], "req-503");
    let body = crate::test_support::json_of(response).await;
    assert_eq!(body["requestId"], "req-503");
    assert_eq!(body["code"], expected_code);

    // Parsing the entire buffer as one document also rejects duplicate events.
    let event: Value = serde_json::from_str(&output.contents()).unwrap();
    assert_eq!(event["level"], "ERROR");
    assert_eq!(event["fields"]["event"], "service_unavailable");
    assert_eq!(event["fields"]["error_kind"], expected_code);
    assert_eq!(event["fields"]["status"], 503);
    assert_eq!(event["span"]["request_id"], "req-503");
}

#[tokio::test]
async fn request_timeout_is_logged_once_with_request_id() {
    // Arrange (inline inputs or shared fixtures)

    // Act + Assert
    check_unavailable(Problem::new(&REQUEST_TIMEOUT, "Timeout"), "request_timeout").await;
}

#[tokio::test]
async fn overload_is_logged_once_with_request_id() {
    // Arrange (inline inputs or shared fixtures)

    // Act + Assert
    check_unavailable(
        Problem::new(&SERVICE_OVERLOADED, "Overload"),
        "service_overloaded",
    )
    .await;
}

#[tokio::test]
async fn unavailable_identity_provider_is_logged_once_with_request_id() {
    // Arrange (inline inputs or shared fixtures)

    // Act + Assert
    check_unavailable(
        Problem::new(&IDENTITY_PROVIDER_UNAVAILABLE, "Unavailable"),
        "identity_provider_unavailable",
    )
    .await;
}
