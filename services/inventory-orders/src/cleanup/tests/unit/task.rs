use super::super::*;

#[tokio::test]
async fn each_cleanup_run_has_a_distinct_correlation_id() {
    // Arrange
    let db = closed_pool().await;
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    run_once(&db).await;
    run_once(&db).await;

    let records = events(&output);

    // Act
    let starts: Vec<_> = records
        .iter()
        .filter(|e| e["fields"]["event"] == "cleanup_started")
        .collect();

    // Assert
    assert_eq!(starts.len(), 2);
    assert_ne!(run_id(starts[0]), run_id(starts[1]));
}

#[tokio::test]
async fn failed_cleanup_preserves_its_correlation_id() {
    // Arrange
    let db = closed_pool().await;
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    run_once(&db).await;

    // Act
    let records = events(&output);

    // Assert
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["fields"]["event"], "cleanup_started");
    assert_eq!(records[1]["fields"]["event"], "cleanup_failed");
    assert_eq!(records[1]["fields"]["error_kind"], "pool_closed");
    assert_eq!(records[1]["level"], "WARN");
    assert_eq!(run_id(&records[0]), run_id(&records[1]));
}

// -----------------------------------------------------------------------------
// Periodic task lifecycle with virtual time (L09, L21)
// -----------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn cleanup_failure_does_not_stop_the_periodic_task() {
    // Arrange
    let db = closed_pool().await;
    let shutdown = CancellationToken::new();
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    let task = spawn(db, shutdown.clone());
    sleep(Duration::from_secs(3599)).await;
    let before_next_tick = events(&output);
    sleep(Duration::from_secs(2)).await;
    shutdown.cancel();

    // Act
    timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();

    // Assert
    assert_eq!(before_next_tick.len(), 2);
    assert_eq!(before_next_tick[1]["fields"]["event"], "cleanup_failed");
    let records = events(&output);
    assert_eq!(records.len(), 4);
    assert_eq!(records[2]["fields"]["event"], "cleanup_started");
    assert_eq!(records[3]["fields"]["event"], "cleanup_failed");
    assert_ne!(run_id(&records[0]), run_id(&records[2]));
}

#[tokio::test(start_paused = true)]
async fn shutdown_stops_the_periodic_task_before_the_next_tick() {
    // Arrange
    let db = closed_pool().await;
    let shutdown = CancellationToken::new();
    let task = spawn(db, shutdown.clone());

    // Act
    sleep(Duration::from_secs(1)).await;

    // Assert
    assert!(!task.is_finished());

    shutdown.cancel();

    timeout(Duration::from_secs(1), task)
        .await
        .expect("cleanup must stop without waiting for the hourly tick")
        .expect("cleanup must exit normally");
}
