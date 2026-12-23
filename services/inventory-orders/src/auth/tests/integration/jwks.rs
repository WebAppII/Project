//! Key selection, expiry and refresh coordination (L23).

use super::super::*;

#[tokio::test]
async fn reuses_a_cached_key_without_the_server() {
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
    let first = verifier.verify(&jwt).await.unwrap();

    // Assert
    assert_eq!(first.sub.as_deref(), Some("customer-1"));
    server.stop().await;
    let second = verifier.verify(&jwt).await.unwrap();
    assert_eq!(second.sub.as_deref(), Some("customer-1"));
}

#[tokio::test]
async fn reports_jwks_server_failure() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::INTERNAL_SERVER_ERROR).await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;

    // Act
    server.stop().await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
}

#[tokio::test]
async fn reports_a_malformed_document() {
    // Arrange
    let (url, server) = serve_jwks(json!({"not":"a jwks"}), StatusCode::OK).await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;

    // Act
    server.stop().await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
}

#[tokio::test]
async fn reports_invalid_rsa_components() {
    // Arrange
    let (url, server) = serve_jwks(
        json!({"keys":[{"kid":"test-key","kty":"RSA","n":"!","e":"AQAB"}]}),
        StatusCode::OK,
    )
    .await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;

    // Act
    server.stop().await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
}

#[tokio::test]
async fn rejects_a_missing_key() {
    // Arrange
    let (url, server) = serve_jwks(json!({"keys":[]}), StatusCode::OK).await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;

    // Act
    server.stop().await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn reports_an_unreachable_jwks_endpoint() {
    // Arrange
    let verifier = verifier("http://127.0.0.1:1/".to_owned());
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("test-key"),
    );

    // Act
    let actual = verifier.verify(&jwt).await;

    // Assert
    assert!(matches!(actual, Err(crate::auth::AuthError::Unavailable)));
}

#[tokio::test]
async fn rejects_wrong_type() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("wrong-type"),
    );

    let result = verifier.verify(&jwt).await;

    // Act
    server.stop().await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_wrong_alg() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("wrong-alg"),
    );

    let result = verifier.verify(&jwt).await;

    // Act
    server.stop().await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_wrong_use() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("wrong-use"),
    );

    let result = verifier.verify(&jwt).await;

    // Act
    server.stop().await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn refreshes_an_expired_known_key() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    // A known key with stale material isolates expiry from a missing kid.
    *verifier.keys.write().await = Some(CachedKeys {
        fetched_at: Instant::now() - Duration::from_secs(61),
        keys: HashMap::from([("test-key".into(), ("!".into(), "AQAB".into()))]),
    });

    let result = verifier.decoding_key("test-key").await;

    // Act
    server.stop().await;

    // Assert
    assert!(result.is_ok());
}

#[tokio::test]
async fn rotation_refreshes_a_missing_key_before_the_cache_expires() {
    // Arrange
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);

    *verifier.keys.write().await = Some(CachedKeys {
        fetched_at: Instant::now() - Duration::from_secs(10),
        keys: HashMap::new(),
    });

    let result = verifier.decoding_key("test-key").await;

    // Act
    server.stop().await;

    // Assert
    assert!(result.is_ok());
    assert!(verifier.decoding_key("test-key").await.is_ok());
}
