//! PostgreSQL adapter for hold lookup and transactional reservations (L15, L17, L19).

use crate::domain::{
    CustomerId, Hold, HoldId, HoldState, ReadScope, RequestKey, SeatId, SessionId,
};
use crate::holds::ports::{HoldReader, HoldReleaser, HoldTransaction, HoldTransactions};
use crate::inventory::SessionInventory;
use crate::service::{ServiceError, corrupt};
use crate::store::{decode, encode, hold_in_state, lock_basket};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;

// -----------------------------------------------------------------------------
// PostgreSQL row mapping and shared lookup (L17, L24)
// -----------------------------------------------------------------------------

struct HoldRow {
    response: Value,
    expires_at: DateTime<Utc>,
    checked_at: DateTime<Utc>,
    converted: bool,
    released: bool,
}

struct ReplayRow {
    seat_ids: Vec<String>,
    response: Value,
}

/// Loads the owner's hold together with its lifecycle flags (L17, L24).
async fn owned_hold(db: &PgPool, id: i64, owner: &str) -> Result<Option<HoldRow>, sqlx::Error> {
    sqlx::query_as!(
        HoldRow,
        r#"SELECT response, expires_at, now() AS "checked_at!", converted, released
           FROM holds WHERE id=$1 AND customer_id=$2"#,
        id,
        owner
    )
    .fetch_optional(db)
    .await
}

/// Preserve the owner-scoped lookup used by order integration tests.
#[cfg(test)]
pub(crate) async fn find_hold(
    db: &PgPool,
    id: i64,
    owner: &str,
) -> Result<Option<(Value, DateTime<Utc>, DateTime<Utc>, bool)>, sqlx::Error> {
    Ok(owned_hold(db, id, owner)
        .await?
        .map(|row| (row.response, row.expires_at, row.checked_at, row.converted)))
}

// -----------------------------------------------------------------------------
// Hold lookup (L24)
// -----------------------------------------------------------------------------

impl HoldReader for PgPool {
    async fn find_hold(
        &self,
        hold: HoldId,
        scope: &ReadScope,
    ) -> Result<Option<Hold>, ServiceError> {
        // Keep ownership checks in SQL for customer lookups (L24).
        let row = match scope {
            ReadScope::Own(customer) => owned_hold(self, hold.number(), customer.as_str()).await?,
            ReadScope::All => {
                sqlx::query_as!(
                    HoldRow,
                    r#"SELECT response, expires_at, now() AS "checked_at!", converted, released
                       FROM holds WHERE id=$1"#,
                    hold.number()
                )
                .fetch_optional(self)
                .await?
            }
        };

        row.map(|row| {
            hold_in_state(
                row.response,
                row.expires_at,
                row.checked_at,
                row.converted,
                row.released,
            )
        })
        .transpose()
    }
}

// -----------------------------------------------------------------------------
// Transactional reservations (L19)
// -----------------------------------------------------------------------------

fn seat_texts(seats: &[SeatId]) -> Vec<String> {
    seats.iter().map(|seat| seat.as_str().to_owned()).collect()
}

impl HoldTransactions for crate::state::App {
    type Transaction = sqlx::Transaction<'static, sqlx::Postgres>;

    async fn contention_hint(&self, session: &SessionId, seats: &[SeatId]) -> bool {
        match &self.leases {
            Some(redis) => redis.busy(session, seats).await,
            None => false,
        }
    }

    async fn begin_hold(&self) -> Result<Self::Transaction, ServiceError> {
        Ok(self.db.begin().await?)
    }
}

impl HoldTransactions for PgPool {
    type Transaction = sqlx::Transaction<'static, sqlx::Postgres>;

    async fn begin_hold(&self) -> Result<Self::Transaction, ServiceError> {
        Ok(self.begin().await?)
    }
}

impl HoldTransaction for sqlx::Transaction<'static, sqlx::Postgres> {
    async fn try_lock_request(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<bool, ServiceError> {
        // Fail immediately when another transaction owns this key (L11, L19).
        let lock_key = format!("{session}:{customer}:{key}");
        Ok(sqlx::query_scalar!(
            r#"SELECT pg_try_advisory_xact_lock(hashtextextended($1, 6830)) AS "locked!""#,
            lock_key
        )
        .fetch_one(&mut **self)
        .await?)
    }

    async fn load_session_configuration(
        &mut self,
        session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError> {
        sqlx::query_scalar!(
            "SELECT configuration FROM inventory WHERE session_id = $1",
            session.as_str()
        )
        .fetch_optional(&mut **self)
        .await?
        .map(|stored| decode(stored, "session configuration"))
        .transpose()
    }

    async fn lock_basket(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        seats: &[SeatId],
    ) -> Result<(), ServiceError> {
        let seats: Vec<_> = seats.iter().map(SeatId::as_str).collect();
        Ok(lock_basket(self, session.as_str(), customer.as_str(), &seats).await?)
    }

    async fn find_previous_hold(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<Option<(Vec<SeatId>, Hold)>, ServiceError> {
        let Some(row) = sqlx::query_as!(
            ReplayRow,
            "SELECT h.seat_ids, h.response
         FROM hold_idempotency AS i
         JOIN holds AS h ON h.session_id = i.session_id AND h.id = i.hold_id
         WHERE i.session_id = $1
           AND i.customer_id = $2
           AND i.request_key = $3
           AND i.expires_at > clock_timestamp()",
            session.as_str(),
            customer.as_str(),
            key.to_string()
        )
        .fetch_optional(&mut **self)
        .await?
        else {
            return Ok(None);
        };
        // Replay the original response even if the hold has since expired or changed (L11).
        let hold = decode(row.response, "hold")?;
        Ok(Some((
            row.seat_ids
                .into_iter()
                .map(SeatId::new)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| corrupt("seat ID"))?,
            hold,
        )))
    }

    async fn current_time(&mut self) -> Result<DateTime<Utc>, ServiceError> {
        // Read the wall clock after waiting for locks (L19).
        Ok(
            sqlx::query_scalar!(r#"SELECT clock_timestamp() AS "current_time!""#)
                .fetch_one(&mut **self)
                .await?,
        )
    }

    async fn any_seat_claimed(
        &mut self,
        session: &SessionId,
        requested: &[SeatId],
        now: DateTime<Utc>,
    ) -> Result<bool, ServiceError> {
        let requested = seat_texts(requested);
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS(SELECT 1 FROM seat_claims WHERE session_id=$1
         AND seat_id=ANY($2) AND (expires_at IS NULL OR expires_at > $3)) AS "claimed!""#,
            session.as_str(),
            requested.as_slice() as &[String],
            now
        )
        .fetch_one(&mut **self)
        .await?)
    }

    async fn active_hold_seat_count(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        now: DateTime<Utc>,
    ) -> Result<i64, ServiceError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT COALESCE(sum(cardinality(seat_ids)),0) AS "count!"
           FROM holds
           WHERE session_id=$1
             AND customer_id=$2
             AND NOT converted
             AND NOT released
             AND expires_at > $3"#,
            session.as_str(),
            customer.as_str(),
            now
        )
        .fetch_one(&mut **self)
        .await?)
    }

    async fn insert_hold(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
        expiry: DateTime<Utc>,
        requested: &[SeatId],
    ) -> Result<HoldId, ServiceError> {
        let requested = seat_texts(requested);
        let id = sqlx::query_scalar!(
            "INSERT INTO holds (session_id, customer_id, request_key, expires_at, seat_ids)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
            session.as_str(),
            customer.as_str(),
            key.to_string(),
            expiry,
            requested.as_slice() as &[String]
        )
        .fetch_one(&mut **self)
        .await?;
        HoldId::new(id).ok_or_else(|| corrupt("hold ID"))
    }

    async fn reserve_seats_for_hold(
        &mut self,
        session: &SessionId,
        requested: &[SeatId],
        hold: HoldId,
        now: DateTime<Utc>,
        expiry: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        // Replace expired claims only. Order claims have no expiry (L19).
        let requested = seat_texts(requested);
        sqlx::query!(
            "DELETE FROM seat_claims
         WHERE session_id=$1 AND seat_id=ANY($2) AND expires_at <= $3",
            session.as_str(),
            requested.as_slice() as &[String],
            now
        )
        .execute(&mut **self)
        .await?;

        sqlx::query!(
            "INSERT INTO seat_claims (session_id, seat_id, hold_id, expires_at)
         SELECT $1::text, unnest($2::text[]), $3::bigint, $4::timestamptz",
            session.as_str(),
            requested.as_slice() as &[String],
            hold.number(),
            expiry
        )
        .execute(&mut **self)
        .await?;

        Ok(())
    }

    async fn save_hold(&mut self, hold: &Hold) -> Result<(), ServiceError> {
        // Keep the original response for retries (L11).
        let response = encode(hold)?;
        sqlx::query!(
            "UPDATE holds SET response=$2 WHERE id=$1",
            hold.hold_id.number(),
            response
        )
        .execute(&mut **self)
        .await?;

        Ok(())
    }

    async fn save_hold_idempotency(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
        hold: HoldId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        // The caller holds the key lock and has ruled out a valid replay (L11, L19).
        sqlx::query!(
            "INSERT INTO hold_idempotency (
             session_id, customer_id, request_key, hold_id, expires_at
         )
         VALUES ($1, $2, $3, $4, $5::timestamptz + interval '24 hours')
         ON CONFLICT (session_id, customer_id, request_key)
         DO UPDATE SET
             hold_id = EXCLUDED.hold_id,
             expires_at = EXCLUDED.expires_at",
            session.as_str(),
            customer.as_str(),
            key.to_string(),
            hold.number(),
            created_at
        )
        .execute(&mut **self)
        .await?;

        Ok(())
    }

    async fn commit(self) -> Result<(), ServiceError> {
        Ok(sqlx::Transaction::commit(self).await?)
    }
}

// -----------------------------------------------------------------------------
// Hold release (L11, L17, L19, L24)
// -----------------------------------------------------------------------------

impl HoldReleaser for PgPool {
    async fn release_owned(
        &self,
        hold: HoldId,
        customer: &CustomerId,
        matches_version: impl FnOnce(u32) -> bool + Send,
    ) -> Result<(), ServiceError> {
        let mut tx = self.begin().await?;

        let id = hold.number();
        let owner = customer.as_str();

        // Restrict the lookup to the authenticated customer (L24).
        let basket = sqlx::query!(
            "SELECT session_id, seat_ids
             FROM holds
             WHERE id=$1 AND customer_id=$2",
            id,
            owner
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ServiceError::HoldNotFound)?;

        // Acquire locks in the same order as checkout (L19).
        let seats: Vec<_> = basket.seat_ids.iter().map(String::as_str).collect();

        lock_basket(&mut tx, &basket.session_id, owner, &seats).await?;

        // Read the current lifecycle state under the row lock (L19).
        let row = sqlx::query!(
            r#"SELECT converted, released, expires_at,
                      clock_timestamp() AS "checked_at!"
               FROM holds
               WHERE id=$1 AND customer_id=$2
               FOR UPDATE"#,
            id,
            owner
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ServiceError::HoldNotFound)?;

        let state = if row.released {
            HoldState::Released
        } else {
            HoldState::at(row.converted, row.expires_at, row.checked_at)
        };

        // A converted hold cannot release seats assigned to an order.
        if state == HoldState::Converted {
            return Err(ServiceError::HoldInactive);
        }

        // Check the version inside the transaction before changing state
        // to prevent lost updates (L11, L19).
        if !matches_version(state.version()) {
            return Err(ServiceError::PreconditionFailed);
        }

        // Expired and previously released holds require no changes (L11).
        if state == HoldState::Active {
            sqlx::query!(
                "UPDATE holds
                 SET released=true
                 WHERE id=$1 AND customer_id=$2",
                id,
                owner
            )
            .execute(&mut *tx)
            .await?;

            // Delete only claims belonging to this hold.
            sqlx::query!(
                "DELETE FROM seat_claims
                 WHERE session_id=$1 AND hold_id=$2",
                basket.session_id,
                id
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;

        Ok(())
    }
}
