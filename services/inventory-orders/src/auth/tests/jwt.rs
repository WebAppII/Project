//! Bearer token and JWT validation (L23).

use super::*;

#[test]
fn creates_verifier_from_the_default_configuration() {
    JwtVerifier::new(&crate::config::KeycloakConfig::default()).unwrap();
}

#[test]
fn extracts_only_non_empty_bearer_tokens() {
    use crate::auth::jwt::bearer_token;
    use axum::http::{HeaderMap, HeaderValue, header};

    assert_eq!(bearer_token(&HeaderMap::new()), None);
    for value in ["Basic token", "Bearer", "Bearer   ", "Bearer token extra"] {
        let mut headers = HeaderMap::new();
        headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        if value == "Bearer token extra" {
            assert_eq!(bearer_token(&headers), Some("token extra"));
        } else {
            assert_eq!(bearer_token(&headers), None);
        }
    }
    let mut invalid = HeaderMap::new();
    invalid.insert(
        header::AUTHORIZATION,
        HeaderValue::from_bytes(b"\xff").unwrap(),
    );
    assert_eq!(bearer_token(&invalid), None);
}

#[tokio::test]
async fn rejects_hs256() {
    let verifier = verifier("http://127.0.0.1:1/".to_owned());
    let wrong_algorithm = token(&[], Some("customer-1"), Algorithm::HS256, Some("test-key"));
    assert!(matches!(
        verifier.verify(&wrong_algorithm).await,
        Err(crate::auth::AuthError::InvalidToken)
    ));
}

#[tokio::test]
async fn rejects_a_missing_kid() {
    let verifier = verifier("http://127.0.0.1:1/".to_owned());
    let missing_key_id = token(&[], Some("customer-1"), Algorithm::RS256, None);
    assert!(matches!(
        verifier.verify(&missing_key_id).await,
        Err(crate::auth::AuthError::InvalidToken)
    ));
}

#[tokio::test]
async fn requires_a_bearer_token() {
    let verifier = verifier("http://127.0.0.1:1/".to_owned());

    assert!(matches!(
        verifier
            .authenticate_customer(&axum::http::HeaderMap::new())
            .await,
        Err(crate::auth::AuthError::MissingToken)
    ));
}

#[tokio::test]
async fn rejects_expired_token() {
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

    let result = verifier.verify(&jwt).await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_future_token() {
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

    let result = verifier.verify(&jwt).await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_foreign_issuer_token() {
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

    let result = verifier.verify(&jwt).await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_wrong_audience_token() {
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

    let result = verifier.verify(&jwt).await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_a_tampered_signature() {
    let (verifier, valid, _, _) = router_test_credentials().await;
    let tampered = format!("{}x", valid);

    assert!(matches!(
        verifier.verify(&tampered).await,
        Err(crate::auth::AuthError::InvalidToken)
    ));
}

#[tokio::test]
async fn authenticates_a_customer() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("test-key"),
    );

    let customer = verifier.authenticate_customer(&bearer(&jwt)).await.unwrap();
    assert_eq!(customer, "customer-1");
    server.stop().await;
}
