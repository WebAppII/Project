//! Key selection, expiry and refresh coordination (L23).

use super::*;

#[tokio::test]
async fn reuses_a_cached_key_without_the_server() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("test-key"),
    );

    let first = verifier.verify(&jwt).await.unwrap();
    assert_eq!(first.sub.as_deref(), Some("customer-1"));
    server.stop().await;
    let second = verifier.verify(&jwt).await.unwrap();
    assert_eq!(second.sub.as_deref(), Some("customer-1"));
}

#[tokio::test]
async fn reports_jwks_server_failure() {
    let (url, server) = serve_jwks(jwks(), StatusCode::INTERNAL_SERVER_ERROR).await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;
    server.stop().await;

    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
}

#[tokio::test]
async fn reports_a_malformed_document() {
    let (url, server) = serve_jwks(json!({"not":"a jwks"}), StatusCode::OK).await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;
    server.stop().await;

    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
}

#[tokio::test]
async fn reports_invalid_rsa_components() {
    let (url, server) = serve_jwks(
        json!({"keys":[{"kid":"test-key","kty":"RSA","n":"!","e":"AQAB"}]}),
        StatusCode::OK,
    )
    .await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;
    server.stop().await;

    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
}

#[tokio::test]
async fn rejects_a_missing_key() {
    let (url, server) = serve_jwks(json!({"keys":[]}), StatusCode::OK).await;
    let verifier = verifier(url);

    let result = verifier.decoding_key("test-key").await;
    server.stop().await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn reports_an_unreachable_jwks_endpoint() {
    let verifier = verifier("http://127.0.0.1:1/".to_owned());
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("test-key"),
    );
    assert!(matches!(
        verifier.verify(&jwt).await,
        Err(crate::auth::AuthError::Unavailable)
    ));
}

#[tokio::test]
async fn rejects_wrong_type() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("wrong-type"),
    );

    let result = verifier.verify(&jwt).await;
    server.stop().await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_wrong_alg() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("wrong-alg"),
    );

    let result = verifier.verify(&jwt).await;
    server.stop().await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn rejects_wrong_use() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    let jwt = token(
        &["CUSTOMER"],
        Some("customer-1"),
        Algorithm::RS256,
        Some("wrong-use"),
    );

    let result = verifier.verify(&jwt).await;
    server.stop().await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}

#[tokio::test]
async fn refreshes_an_expired_known_key() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);
    // A known key with stale material isolates expiry from a missing kid.
    *verifier.keys.write().await = Some(CachedKeys {
        fetched_at: Instant::now() - Duration::from_secs(61),
        keys: HashMap::from([("test-key".into(), ("!".into(), "AQAB".into()))]),
    });

    let result = verifier.decoding_key("test-key").await;
    server.stop().await;

    assert!(result.is_ok());
}

#[tokio::test]
async fn rejects_unknown_kid_in_a_fresh_cache() {
    let (verifier, _, _, _) = router_test_credentials().await;

    let result = verifier.decoding_key("unknown").await;

    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}
#[tokio::test]
async fn uses_fresh_cache_after_waiting_for_another_refresh() {
    let verifier = verifier("http://127.0.0.1:1/".to_owned());
    *verifier.keys.write().await = Some(CachedKeys {
        fetched_at: Instant::now() - Duration::from_secs(61),
        keys: HashMap::new(),
    });

    let refresh_guard = verifier.refresh_lock.lock().await;
    let task_verifier = verifier.clone();
    let (started, waiting) = oneshot::channel();
    let task = tokio::spawn(async move {
        let _ = started.send(());
        task_verifier.decoding_key("test-key").await
    });
    waiting.await.unwrap();

    *verifier.keys.write().await = Some(CachedKeys {
        fetched_at: Instant::now(),
        keys: HashMap::from([(
            "test-key".to_owned(),
            (MODULUS.to_owned(), "AQAB".to_owned()),
        )]),
    });
    drop(refresh_guard);

    assert!(task.await.unwrap().is_ok());
}

// -----------------------------------------------------------------------------
// Signing key rotation and refresh coordination
// -----------------------------------------------------------------------------

#[tokio::test]
async fn rotation_refreshes_a_missing_key_before_the_cache_expires() {
    let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
    let verifier = verifier(url);

    *verifier.keys.write().await = Some(CachedKeys {
        fetched_at: Instant::now() - Duration::from_secs(10),
        keys: HashMap::new(),
    });

    let result = verifier.decoding_key("test-key").await;

    server.stop().await;

    assert!(result.is_ok());
    assert!(verifier.decoding_key("test-key").await.is_ok());
}

#[tokio::test]
async fn recent_failed_refresh_does_not_start_another_request() {
    let verifier = verifier("http://127.0.0.1:1/".into());
    let previous = Instant::now();

    *verifier.refresh_lock.lock().await = Some(previous);

    let result = verifier.decoding_key("unknown").await;

    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
    assert_eq!(*verifier.refresh_lock.lock().await, Some(previous));
}
