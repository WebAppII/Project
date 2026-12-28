use super::super::*;

#[test]
fn nested_spans_preserve_the_request_id() {
    // Arrange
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

    // Act
    let event: serde_json::Value = parse_event(&out);

    // Assert
    assert_eq!(event["span"]["name"], "create_hold");
    assert_eq!(event["span"]["hold_id"], 5);

    let spans = event["spans"].as_array().unwrap();

    assert!(
        spans
            .iter()
            .any(|span| { span["name"] == "http_request" && span["request_id"] == "req-3" })
    );
}

fn check_error_context(level: &str) {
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

    let event: serde_json::Value = parse_event(&out);

    assert_eq!(event["level"], "ERROR");
    assert_eq!(event["fields"]["event"], "database_failed");
    assert_eq!(event["span"]["request_id"], "req-2");
}

#[test]
fn warn_preserves_the_request_id() {
    // Arrange (inline inputs or shared fixtures)

    // Act + Assert
    check_error_context("warn");
}

#[test]
fn error_preserves_the_request_id() {
    // Arrange (inline inputs or shared fixtures)

    // Act + Assert
    check_error_context("error");
}

// -----------------------------------------------------------------------------
// Field and target filtering
// -----------------------------------------------------------------------------

#[test]
fn module_override_enables_debug() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let out = capture(
        LogFormat::Pretty,
        "info,inventory_orders::logging=debug",
        || {
            tracing::debug!("Visible diagnostic");
        },
    );

    // Assert
    assert!(out.contains("Visible diagnostic"));
}

#[test]
fn excludes_authorization() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let out = capture(LogFormat::Pretty, "info", || {
        tracing::info!("Visible control");
        tracing::info!(authorization = "secret-1", "Credential");
    });

    // Assert
    assert!(out.contains("Visible control"));
    assert!(!out.contains("secret-"));
}

#[test]
fn excludes_body() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let out = capture(LogFormat::Pretty, "info", || {
        tracing::info!("Visible control");
        tracing::warn!(body = "secret-2", "Payload");
    });

    // Assert
    assert!(out.contains("Visible control"));
    assert!(!out.contains("secret-"));
}

#[test]
fn excludes_external_target() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let out = capture(LogFormat::Pretty, "info", || {
        tracing::info!("Visible control");
        tracing::error!(target: "sqlx", "secret-3");
    });

    // Assert
    assert!(out.contains("Visible control"));
    assert!(!out.contains("secret-"));
}
