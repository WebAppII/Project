//! Browser preflight requests through the application router (L24).

use crate::test_support::unreachable_database;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use tower::ServiceExt;

async fn preflight(origins: Vec<String>, path: &str) -> axum::response::Response {
    preflight_for(origins, path, "GET", None).await
}

async fn preflight_for(
    origins: Vec<String>,
    path: &str,
    method: &str,
    headers: Option<&str>,
) -> axum::response::Response {
    let (verifier, ..) = crate::auth::tests::router_test_credentials().await;
    let cors = crate::router::CorsConfig {
        allowed_origins: origins,
        ..Default::default()
    };
    let state = crate::router::App {
        db: unreachable_database(),
        verifier,
    };
    let app = crate::router::router(state, crate::router::Duration::from_secs(5), &cors);
    let request = Request::builder()
        .method("OPTIONS")
        .uri(path)
        .header("origin", "https://app.example.com")
        .header("access-control-request-method", method);
    let request = match headers {
        Some(names) => request.header("access-control-request-headers", names),
        None => request,
    };
    let request = request.body(Body::empty()).unwrap();
    app.oneshot(request).await.unwrap()
}

#[tokio::test]
async fn disabled_cors_leaves_options_to_the_router() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = preflight(vec![], "/health").await;

    // Assert
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
    assert!(response.headers().contains_key("x-request-id"));
}

#[tokio::test]
async fn enabled_cors_answers_preflight_for_an_allowed_origin() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = preflight(vec!["https://app.example.com".into()], "/health").await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["access-control-allow-origin"],
        "https://app.example.com"
    );
    assert!(response.headers().contains_key("x-request-id"));
}

#[tokio::test]
async fn preflight_does_not_allow_an_unlisted_origin() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = preflight(vec!["https://other.example.com".into()], "/health").await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
}

#[tokio::test]
async fn protected_route_answers_preflight_without_a_bearer_token() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = preflight(vec!["https://app.example.com".into()], "/holds/hold_1").await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["access-control-allow-origin"],
        "https://app.example.com"
    );
    assert!(response.headers().contains_key("x-request-id"));
}

async fn release_preflight(allowed: &str) -> axum::response::Response {
    preflight_for(
        vec![allowed.into()],
        "/holds/hold_1",
        "DELETE",
        Some("authorization, if-match"),
    )
    .await
}

#[tokio::test]
async fn release_preflight_allows_delete_and_conditional_headers() {
    // Arrange
    let origin = "https://app.example.com";

    // Act
    let response = release_preflight(origin).await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers();
    assert_eq!(headers["access-control-allow-origin"], origin);
    for (name, token) in [
        ("access-control-allow-methods", "DELETE"),
        ("access-control-allow-headers", "authorization"),
        ("access-control-allow-headers", "if-match"),
    ] {
        assert!(
            headers.get_all(name).iter().any(|value| value
                .to_str()
                .unwrap()
                .split(',')
                .any(|item| item.trim().eq_ignore_ascii_case(token))),
            "{name} must include {token}"
        );
    }
}

#[tokio::test]
async fn release_preflight_excludes_unlisted_origins() {
    // Arrange
    let allowed = "https://other.example.com";

    // Act
    let response = release_preflight(allowed).await;

    // Assert
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
}
