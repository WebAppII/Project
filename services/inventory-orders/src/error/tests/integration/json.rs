//! JSON binding, media type and body size limits (L12, L13).

use super::fixtures::{app, parse_body};
use crate::error::{Problem, render_problems};
use axum::{
    Router,
    body::Body,
    extract::DefaultBodyLimit,
    http::{Request, StatusCode, header},
    routing::post,
};
use serde_json::Value;
use tower::ServiceExt;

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
async fn unsupported_media_type_returns_415() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, body) = json_call("text/plain", r#"{"value":1}"#).await;

    // Assert
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["code"], "unsupported_media_type");
}

#[tokio::test]
async fn oversized_body_returns_413() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, body) = json_call("application/json", r#"{"value":12345678901234567890}"#).await;

    // Assert
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "content_too_large");
}

#[tokio::test]
async fn missing_required_field_returns_400() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, body) = json_call("application/json", r#"{"other":1}"#).await;

    // Assert
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "malformed_request");
}

#[tokio::test]
async fn malformed_json_returns_400() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, body) = json_call("application/json", "{").await;

    // Assert
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "malformed_request");
}

#[tokio::test]
async fn valid_json_body_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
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

    // Assert
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(response.extensions().get::<Problem>().is_none());
}
