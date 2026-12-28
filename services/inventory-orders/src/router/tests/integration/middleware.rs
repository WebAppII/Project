//! Overload responses and panic correlation (L13).

#[tokio::test]
async fn overloaded_requests_return_503_with_retry_after() {
    // Arrange
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode, header},
    };
    use tower::ServiceExt;

    let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let occupied = permits.clone().try_acquire_owned().unwrap();

    let app = axum::Router::new()
        .route("/", axum::routing::get(|| async { StatusCode::NO_CONTENT }))
        .layer(axum::middleware::from_fn_with_state(
            permits,
            crate::router::limit_concurrent_requests,
        ))
        .layer(axum::middleware::from_fn(
            crate::router::error::render_problems,
        ));

    // Act
    let response = app
        .clone()
        .oneshot(Request::new(Body::empty()))
        .await
        .unwrap();

    // Assert
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[header::RETRY_AFTER], "1");
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );

    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(problem["code"], "service_overloaded");

    drop(occupied);
    let response = app.oneshot(Request::new(Body::empty())).await.unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_handler_panic_is_logged_with_its_request_id() {
    // Arrange
    let _guard = crate::test_support::isolate_tracing();

    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };

    use crate::{
        logging::{LogFormat, levels, subscriber},
        test_support::LogBuffer,
    };
    use tower::ServiceExt;
    use tracing::instrument::WithSubscriber;

    async fn failing_handler() -> StatusCode {
        panic!("test handler failure");
    }

    let output = LogBuffer::default();
    let writer = output.clone();
    let subscriber = subscriber(LogFormat::Json, levels("info").unwrap(), move || {
        writer.clone()
    });

    let app = axum::Router::new()
        .route("/", axum::routing::get(failing_handler))
        .layer(tower_http::catch_panic::CatchPanicLayer::custom(
            crate::router::error::panic_to_problem,
        ))
        .layer(axum::middleware::from_fn(
            crate::router::error::render_problems,
        ));
    let app = crate::router::request_id::with_correlation(app);

    let request = Request::builder()
        .uri("/")
        .header("x-request-id", "l13-test-500")
        .body(Body::empty())
        .unwrap();

    // Act
    let response = app
        .oneshot(request)
        .with_subscriber(subscriber)
        .await
        .unwrap();

    // Assert
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.headers()["x-request-id"], "l13-test-500");

    let log = output.contents();
    let events: Vec<serde_json::Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let panic_event = events
        .iter()
        .find(|event| event["fields"]["event"] == "handler_panicked")
        .expect("Expected a handler_panicked event");
    assert_eq!(panic_event["level"], "ERROR");
    assert_eq!(panic_event["span"]["request_id"], "l13-test-500");
    assert_eq!(panic_event["fields"]["message"], "Handler panicked");
    assert!(!log.contains("test handler failure"));
}
