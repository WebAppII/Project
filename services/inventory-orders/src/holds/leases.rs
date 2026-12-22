//! Redis coordinates contention. PostgreSQL decides ownership and sale (L19, L29).
use crate::domain::{SeatId, SessionId};
use redis::aio::ConnectionManager;
use sqlx::PgPool;
use std::time::Duration;
use tokio::time::timeout;

const BUDGET: Duration = Duration::from_millis(100);
const SCRIPT: &str = include_str!("lease.lua");

#[derive(Clone)]
pub(crate) struct Leases(ConnectionManager);

fn key(session: &str, seat: &str) -> String {
    format!("inventory:hold:{}:{session}:{seat}", session.len())
}

impl Leases {
    pub(crate) async fn connect(url: &str) -> redis::RedisResult<Self> {
        redis::Client::open(url)?
            .get_connection_manager()
            .await
            .map(Self)
    }

    // A hit is only a hint. Confirm it in PostgreSQL after checking replay.
    pub(super) async fn busy(&self, session: &SessionId, seats: &[SeatId]) -> bool {
        let keys: Vec<_> = seats
            .iter()
            .map(|s| key(session.as_str(), s.as_str()))
            .collect();
        // A provisional marker sorts below every committed numeric token.
        let mut cmd = redis::cmd("EVAL");
        cmd.arg(include_str!("acquire.lua"))
            .arg(keys.len())
            .arg(keys)
            .arg(format!("!{:032x}", rand::random::<u128>()));
        matches!(
            timeout(BUDGET, cmd.query_async::<i64>(&mut self.0.clone())).await,
            Ok(Ok(0))
        )
    }

    async fn publish(
        &self,
        keys: &[String],
        id: i64,
        deadline: i64,
        active: bool,
    ) -> redis::RedisResult<i64> {
        let fences: Vec<_> = keys.iter().map(|k| format!("fence:{k}")).collect();
        redis::cmd("EVAL")
            .arg(SCRIPT)
            .arg(keys.len() * 2)
            .arg(keys)
            .arg(fences)
            .arg(format!("{id:020}"))
            .arg(deadline)
            .arg(i32::from(active))
            .query_async(&mut self.0.clone())
            .await
    }

    // Read committed data before network I/O. A concurrent change increments revision.
    async fn sync(
        &self,
        db: &PgPool,
        id: i64,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let Some((session, seats, deadline, active, rev)) = sqlx::query_as::<
            _,
            (String, Vec<String>, i64, bool, i64),
        >(
            "SELECT h.session_id,h.seat_ids,floor(extract(epoch from h.expires_at)*1000)::bigint,
             NOT h.released AND NOT h.converted AND h.expires_at>clock_timestamp(),q.revision
             FROM hold_sync q JOIN holds h ON h.id=q.hold_id WHERE h.id=$1",
        )
        .bind(id)
        .fetch_optional(db)
        .await?
        else {
            return Ok(());
        };
        let keys: Vec<_> = seats.iter().map(|s| key(&session, s)).collect();
        if self.publish(&keys, id, deadline, active).await? == 0 && active {
            return Err("lease rejected".into());
        }
        let sql = if active {
            "UPDATE hold_sync SET due_at=now()+interval '30 seconds' WHERE hold_id=$1 AND revision=$2"
        } else {
            "DELETE FROM hold_sync WHERE hold_id=$1 AND revision=$2"
        };
        sqlx::query(sql).bind(id).bind(rev).execute(db).await?;
        Ok(())
    }

    pub(crate) async fn flush(&self, db: &PgPool, id: i64) {
        if !matches!(timeout(BUDGET, self.sync(db, id)).await, Ok(Ok(()))) {
            tracing::warn!(
                event = "hold_sync_pending",
                hold_id = id,
                "Redis sync deferred"
            );
        }
    }

    pub(crate) async fn run(self, db: PgPool, stop: tokio_util::sync::CancellationToken) {
        use tracing::Instrument;
        let mut ticks = tokio::time::interval(Duration::from_secs(2));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                ()=stop.cancelled()=>break,
                _=ticks.tick()=>{}
            }
            let request_id = format!("leases-{:032x}", rand::random::<u128>());
            let span = tracing::info_span!(target:"inventory_orders::context","hold_reconciliation",request_id=%request_id);
            async {
                // Lease a bounded batch. Failed work becomes eligible again automatically.
                let batch = sqlx::query_scalar::<_, i64>(
                    "UPDATE hold_sync SET due_at=now()+interval '5 seconds' WHERE hold_id IN
                     (SELECT hold_id FROM hold_sync WHERE due_at<=now() ORDER BY due_at,hold_id
                      LIMIT 128 FOR UPDATE SKIP LOCKED) RETURNING hold_id",
                )
                .fetch_all(&db)
                .await;
                match batch {
                    Ok(ids) => {
                        for id in ids {
                            if stop.is_cancelled() {
                                break;
                            }
                            self.flush(&db, id).await;
                        }
                    }
                    Err(_) => {
                        tracing::warn!(event = "hold_sync_failed", "Could not fetch pending holds")
                    }
                }
            }
            .instrument(span)
            .await;
        }
    }
}

#[cfg(test)]
mod tests;
