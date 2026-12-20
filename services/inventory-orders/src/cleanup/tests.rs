//! Scheduled cleanup, cancellation and per-run correlation (L09, L25).
//! Only the successful database operation needs PostgreSQL (L22).

use super::{run_once, spawn};
use crate::{
    logging::{LogFormat, levels, subscriber},
    test_support::{LogBuffer, isolate_tracing, unreachable_database},
};
use serde_json::Value;
use sqlx::PgPool;
use std::time::Duration;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

// -----------------------------------------------------------------------------
// Shared fixtures
// -----------------------------------------------------------------------------

async fn closed_pool() -> PgPool {
    let db = unreachable_database();
    db.close().await;
    db
}

// The default Tokio test runtime uses one thread. Keep this thread-local
// subscriber active until the spawned task has stopped (L21).
fn capture() -> (LogBuffer, tracing::subscriber::DefaultGuard) {
    let output = LogBuffer::default();
    let writer = output.clone();
    let logger = subscriber(LogFormat::Json, levels("info").unwrap(), move || {
        writer.clone()
    });
    (output, tracing::subscriber::set_default(logger))
}

fn events(output: &LogBuffer) -> Vec<Value> {
    output
        .contents()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|event| event["span"]["name"] == "idempotency_cleanup")
        .collect()
}

fn run_id(event: &Value) -> &str {
    let id = event["span"]["request_id"].as_str().unwrap();
    let suffix = id.strip_prefix("cleanup-").unwrap();
    assert_eq!(suffix.len(), 32);
    assert!(suffix.bytes().all(|b| b.is_ascii_hexdigit()));
    id
}

// -----------------------------------------------------------------------------
// Correlation across independent runs (L25)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn each_cleanup_run_has_a_distinct_correlation_id() {
    let db = closed_pool().await;
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    run_once(&db).await;
    run_once(&db).await;

    let records = events(&output);
    let starts: Vec<_> = records
        .iter()
        .filter(|e| e["fields"]["event"] == "cleanup_started")
        .collect();
    assert_eq!(starts.len(), 2);
    assert_ne!(run_id(starts[0]), run_id(starts[1]));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn successful_cleanup_preserves_its_correlation_id() {
    let (_container, db) = crate::test_support::database().await;
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    run_once(&db).await;

    let records = events(&output);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["fields"]["event"], "cleanup_started");
    assert_eq!(records[1]["fields"]["event"], "cleanup_completed");
    assert_eq!(records[1]["level"], "INFO");
    assert_eq!(run_id(&records[0]), run_id(&records[1]));
}

#[tokio::test]
async fn failed_cleanup_preserves_its_correlation_id() {
    let db = closed_pool().await;
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    run_once(&db).await;

    let records = events(&output);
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
    let db = closed_pool().await;
    let shutdown = CancellationToken::new();
    let _guard = isolate_tracing();
    let (output, _logger) = capture();

    let task = spawn(db, shutdown.clone());
    sleep(Duration::from_secs(3599)).await;
    let before_next_tick = events(&output);
    sleep(Duration::from_secs(2)).await;
    shutdown.cancel();
    timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();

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
    let db = closed_pool().await;
    let shutdown = CancellationToken::new();
    let task = spawn(db, shutdown.clone());
    sleep(Duration::from_secs(1)).await;
    assert!(!task.is_finished());

    shutdown.cancel();

    timeout(Duration::from_secs(1), task)
        .await
        .expect("cleanup must stop without waiting for the hourly tick")
        .expect("cleanup must exit normally");
}
