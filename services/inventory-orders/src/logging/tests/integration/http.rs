use super::super::*;

#[tokio::test]
async fn json_keeps_context_and_typed_fields_without_credentials() {
    // Arrange
    let _guard = crate::test_support::isolate_tracing();

    use axum::{Router, body::Body, http::Request, routing::get};
    use tower::ServiceExt;
    use tracing::instrument::WithSubscriber;

    let output = LogBuffer::default();
    let writer = output.clone();

    let logger = subscriber(LogFormat::Json, levels("info").unwrap(), move || {
        writer.clone()
    });

    let app = Router::new().route("/", get(async || "ok"));
    let app = crate::request_id::with_correlation(app);

    let req = Request::builder()
        .uri("/?private=secret-query")
        .header("authorization", "Bearer secret-token")
        .header("x-request-id", "abc-123")
        .body(Body::from("secret-body"))
        .unwrap();

    // Act
    let response = app.oneshot(req).with_subscriber(logger).await.unwrap();

    // Assert
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["x-request-id"], "abc-123");

    let out = output.contents();

    assert!(!out.contains("secret-"));

    let event: serde_json::Value = parse_event(&out);

    assert_eq!(event["span"]["request_id"], "abc-123");
    assert_eq!(event["span"]["method"], "GET");
    assert_eq!(event["fields"]["status"], 200);
    assert!(event["fields"]["elapsed_ms"].is_number());
    assert_eq!(event["fields"]["event"], "request_completed");
}
