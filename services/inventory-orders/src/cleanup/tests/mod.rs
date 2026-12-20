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

mod integration;
mod unit;
