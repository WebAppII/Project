//! Public HTTP routes.
use crate::test_support::{client, unreachable_database};
use axum::http::StatusCode;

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
