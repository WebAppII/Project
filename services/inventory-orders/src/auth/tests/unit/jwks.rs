//! Key selection, expiry and refresh coordination (L23).

use super::super::*;

#[tokio::test]
async fn rejects_unknown_kid_in_a_fresh_cache() {
    // Arrange
    let (verifier, _, _, _) = router_test_credentials().await;

    // Act
    let result = verifier.decoding_key("unknown").await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::InvalidToken)));
}
#[tokio::test]
async fn uses_fresh_cache_after_waiting_for_another_refresh() {
    // Arrange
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

    // Act
    drop(refresh_guard);

    // Assert
    assert!(task.await.unwrap().is_ok());
}

#[tokio::test]
async fn recent_failed_refresh_does_not_start_another_request() {
    // Arrange
    let verifier = verifier("http://127.0.0.1:1/".into());
    let previous = Instant::now();

    *verifier.refresh_lock.lock().await = Some(previous);

    // Act
    let result = verifier.decoding_key("unknown").await;

    // Assert
    assert!(matches!(result, Err(crate::auth::AuthError::Unavailable)));
    assert_eq!(*verifier.refresh_lock.lock().await, Some(previous));
}
