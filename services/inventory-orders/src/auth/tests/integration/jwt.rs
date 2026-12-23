//! Bearer token and JWT validation (L23).

use super::super::*;

#[tokio::test]
async fn authenticates_a_customer() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("test-key"),
    );

    // Act
    let customer = verifier.authenticate_customer(&bearer(&jwt)).await.unwrap();

    // Assert
    assert_eq!(customer, "customer-1");
    server.stop().await;
}
