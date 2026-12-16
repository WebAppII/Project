//! Tests for routing, middleware and shared HTTP behaviour (L21, L22).
use crate::test_support::HOLD_KEY;
use crate::test_support::{Client, client, json_of, unreachable_database};
use crate::{price, version};
use axum::http::StatusCode;
use axum::http::{HeaderMap, HeaderValue};
use axum::{body::Body, http::Request};
use serde_json::json;
use tower::ServiceExt;

#[test]
fn parses_eur_prices_to_cents_with_strict_validation() {
    assert_eq!(price("12.34", "EUR"), Some(1234));
    assert_eq!(price("0.00", "EUR"), Some(0));
    assert_eq!(price("1.00", "USD"), None);

    for amount in [
        "1",
        "01.00",
        ".00",
        "1.0",
        "1.000",
        "-1.00",
        "1.a0",
        "18446744073709551616.00",
        "184467440737095516.16",
    ] {
        assert_eq!(price(amount, "EUR"), None, "{amount}");
    }
}

#[test]
fn accepts_only_api_version_one_or_an_omitted_header() {
    assert!(version(&HeaderMap::new()).is_ok());
    let mut supported = HeaderMap::new();
    supported.insert("x-api-version", HeaderValue::from_static("1.0"));
    assert!(version(&supported).is_ok());
    let mut unsupported = HeaderMap::new();
    unsupported.insert("x-api-version", HeaderValue::from_static("2.0"));
    assert!(version(&unsupported).is_err());
}

#[tokio::test]
async fn overloaded_requests_return_503_with_retry_after() {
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
            super::limit_concurrent_requests,
        ))
        .layer(axum::middleware::from_fn(super::error::render_problems));

    let response = app
        .clone()
        .oneshot(Request::new(Body::empty()))
        .await
        .unwrap();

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
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use std::{fs::OpenOptions, sync::Arc};
    use tower::ServiceExt;
    use tracing::instrument::WithSubscriber;

    async fn failing_handler() -> StatusCode {
        panic!("test handler failure");
    }

    let log_path = std::env::temp_dir().join(format!(
        "inventory-orders-panic-{}-{}.log",
        std::process::id(),
        rand::random::<u64>(),
    ));
    let log_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&log_path)
        .unwrap();

    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Arc::new(log_file))
        .finish();

    let app = axum::Router::new()
        .route("/", axum::routing::get(failing_handler))
        .layer(tower_http::catch_panic::CatchPanicLayer::custom(
            super::error::panic_to_problem,
        ))
        .layer(axum::middleware::from_fn(super::error::render_problems))
        .layer(axum::middleware::from_fn(super::request_id::correlate));

    let request = Request::builder()
        .uri("/")
        .header("x-request-id", "l13-test-500")
        .body(Body::empty())
        .unwrap();

    let response = app
        .oneshot(request)
        .with_subscriber(subscriber)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.headers()["x-request-id"], "l13-test-500");

    let log = std::fs::read_to_string(&log_path).unwrap();
    std::fs::remove_file(&log_path).unwrap();
    assert!(
        log.lines().any(|line| {
            line.contains("ERROR")
                && line.contains("Handler panicked")
                && line.contains("l13-test-500")
        }),
        "Expected the panic log to contain the request ID. Logs:\n{log}"
    );
}

// ------------------------------------------------------------ rejected before any query

#[tokio::test]
async fn the_health_check_answers_200() {
    let client = client(unreachable_database()).await;

    assert_eq!(client.get("/health", None).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn an_unknown_route_answers_404() {
    let client = client(unreachable_database()).await;

    assert_eq!(
        client.get("/unknown", None).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_method_the_route_does_not_support_answers_405() {
    let client = client(unreachable_database()).await;

    let response = client.send("POST", "/health", None, None, None).await;

    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}

// ------------------------------------------------------------ authorization matrix

/// Lists the routes tested with missing, invalid, and wrong-role tokens (L22).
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
        ("POST", "/orders", organiser.clone()),
        ("GET", "/orders/ord_1", organiser),
    ]
}

#[tokio::test]
async fn every_protected_route_refuses_a_request_without_a_token_with_401() {
    let client = client(unreachable_database()).await;

    for (method, uri, _) in protected_routes(&client) {
        let response = client
            .send(method, uri, None, Some(HOLD_KEY), Some(json!({})))
            .await;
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
    let client = client(unreachable_database()).await;
    let request = Request::builder()
        .uri("/holds/hold_1")
        .header("x-api-version", "2.0")
        .body(Body::empty())
        .unwrap();

    let response = client.app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "unsupported_api_version");
}

#[tokio::test]
async fn every_protected_route_refuses_an_invalid_token_with_401() {
    let client = client(unreachable_database()).await;

    for (method, uri, _) in protected_routes(&client) {
        let response = client
            .send(
                method,
                uri,
                Some("not-a-jwt"),
                Some(HOLD_KEY),
                Some(json!({})),
            )
            .await;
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
    let client = client(unreachable_database()).await;

    for (method, uri, wrong_role) in protected_routes(&client) {
        let response = client
            .send(
                method,
                uri,
                Some(&wrong_role),
                Some(HOLD_KEY),
                Some(json!({})),
            )
            .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(
            json_of(response).await["code"],
            "forbidden",
            "{method} {uri}"
        );
    }
}
