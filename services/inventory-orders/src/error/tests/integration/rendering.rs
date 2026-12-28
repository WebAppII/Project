//! Problem documents and successful responses (L13).

use super::fixtures::call;
use crate::error::render_problems;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    routing::get,
};
use tower::ServiceExt;

/// A domain conflict carries its own type, title and stable code, not a generic CONFLICT.
#[tokio::test]
async fn domain_failure_is_rendered_with_its_own_class() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, headers, body) = call("GET", "/seat").await;

    // Assert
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

#[tokio::test]
async fn unknown_path_returns_a_404_problem() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, _, body) = call("GET", "/missing").await;

    // Assert
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
}

#[tokio::test]
async fn unsupported_method_returns_a_405_problem_with_allow() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, headers, body) = call("POST", "/seat").await;

    // Assert
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    let allow = headers[header::ALLOW].to_str().unwrap();
    assert!(allow.split(',').any(|method| method.trim() == "GET"));
    assert_eq!(body["code"], "method_not_allowed");
}

#[tokio::test]
async fn problem_renderer_leaves_success_responses_untouched() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let response = Router::new()
        .route("/ok", get(|| async { "ok" }))
        .layer(axum::middleware::from_fn(render_problems))
        .oneshot(Request::builder().uri("/ok").body(Body::empty()).unwrap())
        .await
        .unwrap();

    // Assert
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = axum::body::to_bytes(response.into_body(), 32)
        .await
        .unwrap();
    assert_eq!(bytes.as_ref(), b"ok");
}
