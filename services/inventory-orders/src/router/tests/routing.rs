//! API version selection and public routes (L11, L21).

use crate::{
    http::extract::version,
    test_support::{client, unreachable_database},
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};

#[test]
fn accepts_an_omitted_api_version() {
    assert!(version(&HeaderMap::new()).is_ok());
}

#[test]
fn accepts_api_version_one() {
    let mut supported = HeaderMap::new();
    supported.insert("x-api-version", HeaderValue::from_static("1.0"));
    assert!(version(&supported).is_ok());
}

#[test]
fn rejects_an_unsupported_api_version() {
    let mut unsupported = HeaderMap::new();
    unsupported.insert("x-api-version", HeaderValue::from_static("2.0"));
    assert!(version(&unsupported).is_err());
}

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

#[tokio::test]
async fn check_allow_review() {
    let c = client(unreachable_database()).await;
    let r = c.send("POST", "/health", None, None, None).await;
    println!("allow={:?}", r.headers().get("allow"));
}
