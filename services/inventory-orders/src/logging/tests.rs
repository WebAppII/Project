//! Tests for structured logging, request correlation and sensitive data (L25).
//!
//! Each test captures logs in memory without changing the global subscriber (L21).

use super::{LogFormat, levels, subscriber};
use crate::test_support::LogBuffer;

// -----------------------------------------------------------------------------
// Log capture
// -----------------------------------------------------------------------------

fn capture(format: LogFormat, spec: &str, action: impl FnOnce()) -> String {
    let output = LogBuffer::default();
    let writer = output.clone();

    let logger = subscriber(format, levels(spec).unwrap(), move || writer.clone());

    tracing::subscriber::with_default(logger, action);

    output.contents()
}

// -----------------------------------------------------------------------------
// HTTP request logging and correlation
// -----------------------------------------------------------------------------

#[tokio::test]
async fn json_keeps_context_and_typed_fields_without_credentials() {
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

    let response = app.oneshot(req).with_subscriber(logger).await.unwrap();

    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["x-request-id"], "abc-123");

    let out = output.contents();

    assert!(!out.contains("secret-"));

    let event: serde_json::Value = serde_json::from_str(&out).unwrap();

    assert_eq!(event["span"]["request_id"], "abc-123");
    assert_eq!(event["span"]["method"], "GET");
    assert_eq!(event["fields"]["status"], 200);
    assert!(event["fields"]["elapsed_ms"].is_number());
    assert_eq!(event["fields"]["event"], "request_completed");
}

#[test]
fn nested_spans_preserve_the_request_id() {
    let out = capture(LogFormat::Json, "info", || {
        let request = tracing::info_span!(
            target: "inventory_orders::context",
            "http_request",
            request_id = "req-3"
        );
        let _request = request.enter();

        let hold = tracing::info_span!("create_hold", hold_id = 5);
        let _hold = hold.enter();

        tracing::error!(event = "database_failed", "Database operation failed");
    });

    let event: serde_json::Value = serde_json::from_str(&out).unwrap();

    assert_eq!(event["span"]["name"], "create_hold");
    assert_eq!(event["span"]["hold_id"], 5);

    let spans = event["spans"].as_array().unwrap();

    assert!(
        spans
            .iter()
            .any(|span| { span["name"] == "http_request" && span["request_id"] == "req-3" })
    );
}

#[test]
fn filtering_info_preserves_the_error_context() {
    for level in ["warn", "error"] {
        let out = capture(LogFormat::Json, level, || {
            let span = tracing::info_span!(
                target: "inventory_orders::context",
                "http_request",
                request_id = "req-2"
            );
            let _entered = span.enter();

            tracing::info!("Filtered");
            tracing::error!(event = "database_failed", "Database operation failed");
        });

        assert!(!out.contains("Filtered"));

        let event: serde_json::Value = serde_json::from_str(&out).unwrap();

        assert_eq!(event["level"], "ERROR");
        assert_eq!(event["fields"]["event"], "database_failed");
        assert_eq!(event["span"]["request_id"], "req-2");
    }
}

// -----------------------------------------------------------------------------
// Field and target filtering
// -----------------------------------------------------------------------------

#[test]
fn pretty_allows_module_debug_but_excludes_unapproved_fields_and_targets() {
    let out = capture(
        LogFormat::Pretty,
        "info,inventory_orders::logging=debug",
        || {
            tracing::debug!("Visible diagnostic");
            tracing::info!(authorization = "secret-1", "Credential");
            tracing::warn!(body = "secret-2", "Payload");
            tracing::error!(target: "sqlx", "secret-3");
        },
    );

    assert!(out.contains("Visible diagnostic"));
    assert!(!out.contains("secret-"));
}

// -----------------------------------------------------------------------------
// Database error reporting
// -----------------------------------------------------------------------------

#[test]
fn database_error_details_are_not_logged() {
    let out = capture(LogFormat::Json, "info", || {
        let _ =
            crate::error::Problem::from(crate::service::ServiceError::Database("secret-4".into()));
    });

    assert!(out.contains("database_failed"));
    assert!(!out.contains("secret-4"));
}
