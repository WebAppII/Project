//! Role and customer identity checks (L24).

use super::super::*;

#[tokio::test]
async fn rejects_a_missing_customer_role() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let no_role = token(
        &["INVENTORY_PROVISIONER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("test-key"),
    );

    // Act
    let actual = verifier.authenticate_customer(&bearer(&no_role)).await;

    // Assert
    assert!(matches!(actual, Err(crate::auth::AuthError::Forbidden(_))));
    server.stop().await;
}

#[tokio::test]
async fn rejects_a_blank_customer_subject() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let empty_subject = token(
        &["CUSTOMER"],
        Some("  "),
        Algorithm::RS256,
        Some("test-key"),
    );

    // Act
    let actual = verifier
        .authenticate_customer(&bearer(&empty_subject))
        .await;

    // Assert
    assert!(matches!(actual, Err(crate::auth::AuthError::InvalidToken)));
    server.stop().await;
}
