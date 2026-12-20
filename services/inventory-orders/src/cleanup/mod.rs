//! Scheduled cleanup of expired idempotency keys (L09, L25).

use sqlx::PgPool;
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

const CLEANUP_INTERVAL: Duration = Duration::from_secs(3600);

/// Starts cleanup immediately and then once per hour.
/// The caller awaits the task before closing the database pool (L09).
pub(crate) fn spawn(db: PgPool, shutdown: CancellationToken) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(CLEANUP_INTERVAL);

        // Skip missed ticks to avoid a burst of cleanup operations.
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                // Prioritize cancellation when both branches are ready.
                biased;
                () = shutdown.cancelled() => break,
                _ = interval.tick() => {
                    run_once(&db).await;
                }
            }
        }
    })
}

/// Gives each scheduled run its own correlation ID (L25).
/// A database error is logged and the periodic loop continues (L09).
pub(crate) async fn run_once(db: &PgPool) {
    let request_id = format!("cleanup-{:032x}", rand::random::<u128>());
    let span = tracing::info_span!(
        target: "inventory_orders::context",
        "idempotency_cleanup",
        request_id = %request_id
    );

    async {
        tracing::info!(event = "cleanup_started", "Cleanup started");
        match crate::store::purge_expired_idempotency_keys(db).await {
            Ok(()) => tracing::info!(event = "cleanup_completed", "Cleanup completed"),
            Err(error) => {
                // Log the error category without exposing database details (L25).
                let kind = match error {
                    sqlx::Error::PoolClosed => "pool_closed",
                    sqlx::Error::PoolTimedOut => "pool_timeout",
                    sqlx::Error::Database(_) => "database",
                    _ => "other",
                };
                tracing::warn!(
                    event = "cleanup_failed",
                    error_kind = kind,
                    "Could not purge expired idempotency keys"
                );
            }
        }
    }
    .instrument(span)
    .await
}

#[cfg(test)]
mod tests;
