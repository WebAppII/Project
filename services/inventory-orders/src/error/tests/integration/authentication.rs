//! Bearer challenges for missing credentials, invalid tokens and role failures (L23, L24).

use super::fixtures::call;
use axum::http::{StatusCode, header};

/// A 401 includes the Bearer challenge.
#[tokio::test]
async fn unauthorized_includes_bearer_challenge() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, headers, body) = call("GET", "/auth").await;

    // Assert
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(body["code"], "unauthorized");
}

#[tokio::test]
async fn missing_credentials_return_a_bare_bearer_challenge() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, headers, body) = call("GET", "/auth/missing").await;

    // Assert
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");
    assert_eq!(body["code"], "unauthorized");
}

#[tokio::test]
async fn invalid_token_returns_401_with_invalid_token_challenge() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, headers, body) = call("GET", "/auth/invalid").await;

    // Assert
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let challenge = headers[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(
        challenge.starts_with(r#"Bearer error="invalid_token""#),
        "{challenge}"
    );
    assert_eq!(body["code"], "unauthorized");
}

#[tokio::test]
async fn missing_role_returns_403_with_insufficient_scope_challenge() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let (status, headers, body) = call("GET", "/auth/role").await;

    // Assert
    assert_eq!(status, StatusCode::FORBIDDEN);
    let challenge = headers[header::WWW_AUTHENTICATE].to_str().unwrap();
    assert!(
        challenge.starts_with(r#"Bearer error="insufficient_scope""#),
        "{challenge}"
    );
    assert_eq!(body["code"], "forbidden");
    assert_eq!(body["detail"], "Missing customer role");
}
