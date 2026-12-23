//! Bearer token and JWT validation (L23).

use super::super::*;

#[test]
fn creates_verifier_from_the_default_configuration() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let result = JwtVerifier::new(&crate::config::KeycloakConfig::default());

    // Assert
    assert!(result.is_ok());
}

#[test]
fn extracts_only_non_empty_bearer_tokens() {
    // Arrange
    use crate::auth::jwt::bearer_token;
    use axum::http::{HeaderMap, HeaderValue, header};

    // Act
    let empty = HeaderMap::new();
    let actual = bearer_token(&empty);

    // Assert
    assert_eq!(actual, None);
    for value in ["Basic token", "Bearer", "Bearer   ", "Bearer token extra"] {
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        if value == "Bearer token extra" {
            // Act
            let actual = bearer_token(&headers);

            // Assert
            assert_eq!(actual, Some("token extra"));
        } else {
            // Act
            let actual = bearer_token(&headers);

            // Assert
            assert_eq!(actual, None);
        }
    }
    let mut invalid = HeaderMap::new();
    invalid.insert(
        header::AUTHORIZATION,
        HeaderValue::from_bytes(b"\xff").unwrap(),
    );

    // Act
    let actual = bearer_token(&invalid);

    // Assert
    assert_eq!(actual, None);
}

#[tokio::test]
async fn rejects_hs256() {
    // Arrange
    let verifier = verifier("http://127.0.0.1:1/".to_owned());
    let wrong_algorithm = token(&[], Some("customer-1"), Algorithm::HS256, Some("test-key"));

    // Act
    let actual = verifier.verify(&wrong_algorithm).await;

    // Assert
    assert!(matches!(actual, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_a_missing_kid() {
    // Arrange
    let verifier = verifier("http://127.0.0.1:1/".to_owned());
    let missing_key_id = token(&[], Some("customer-1"), Algorithm::RS256, None);

    // Act
    let actual = verifier.verify(&missing_key_id).await;

    // Assert
    assert!(matches!(actual, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn requires_a_bearer_token() {
    // Arrange
    let verifier = verifier("http://127.0.0.1:1/".to_owned());

    // Act
    let actual = verifier
        .authenticate_customer(&axum::http::HeaderMap::new())
        .await;

    // Assert
    assert!(matches!(actual, Err(crate::auth::AuthError::MissingToken)));
}

#[tokio::test]
async fn rejects_expired_token() {
    // Arrange
    let (verifier, _, _, _) = router_test_credentials().await;
    let now = jsonwebtoken::get_current_timestamp();
    let mut claims = json!({"iss":ISSUER,"aud":"inventory-orders","exp":now+3600,
        "sub":"customer-1","realm_access":{"roles":["CUSTOMER"]}});
    claims["exp"] = json!(1);
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    let jwt = encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
    )
    .unwrap();

    // Act
    let result = verifier.verify(&jwt).await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_future_token() {
    // Arrange
    let (verifier, _, _, _) = router_test_credentials().await;
    let now = jsonwebtoken::get_current_timestamp();
    let mut claims = json!({"iss":ISSUER,"aud":"inventory-orders","exp":now+3600,
        "sub":"customer-1","realm_access":{"roles":["CUSTOMER"]}});
    claims["nbf"] = json!(now + 600);
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    let jwt = encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
    )
    .unwrap();

    // Act
    let result = verifier.verify(&jwt).await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_foreign_issuer_token() {
    // Arrange
    let (verifier, _, _, _) = router_test_credentials().await;
    let now = jsonwebtoken::get_current_timestamp();
    let mut claims = json!({"iss":ISSUER,"aud":"inventory-orders","exp":now+3600,
        "sub":"customer-1","realm_access":{"roles":["CUSTOMER"]}});
    claims["iss"] = json!("https://wrong.example");
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    let jwt = encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
    )
    .unwrap();

    // Act
    let result = verifier.verify(&jwt).await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_wrong_audience_token() {
    // Arrange
    let (verifier, _, _, _) = router_test_credentials().await;
    let now = jsonwebtoken::get_current_timestamp();
    let mut claims = json!({"iss":ISSUER,"aud":"inventory-orders","exp":now+3600,
        "sub":"customer-1","realm_access":{"roles":["CUSTOMER"]}});
    claims["aud"] = json!("wrong-audience");
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some("test-key".into());
    let jwt = encode(
        &header,
        &claims,
        &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
    )
    .unwrap();

    // Act
    let result = verifier.verify(&jwt).await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_a_tampered_signature() {
    // Arrange
    let (verifier, valid, _, _) = router_test_credentials().await;

    // Act
    let tampered = format!("{}x", valid);

    // Assert
    assert!(matches!(
        verifier.verify(&tampered).await,
        Err(crate::auth::AuthError::InvalidToken)
    ));
}
