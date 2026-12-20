//! PostgreSQL adapter for holds (L17, L19).
use crate::domain::{CustomerId, Hold, HoldId, RequestKey, SeatId, SessionId};
use crate::holds::ports::{HoldReader, HoldTransaction, HoldTransactions};
use crate::inventory::service::SessionInventory;
use crate::service::{ServiceError, corrupt};
use crate::store::{decode, encode, hold_in_state, lock_basket};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;

/// Loads the owner's hold response together with its expiry and conversion flags.
pub(crate) async fn find_hold(
    db: &PgPool,
    id: i64,
    owner: &str,
) -> Result<Option<(Value, DateTime<Utc>, DateTime<Utc>, bool)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT response, expires_at, now(), converted
         FROM holds WHERE id=$1 AND customer_id=$2",
    )
    .bind(id)
    .bind(owner)
    .fetch_optional(db)
    .await
}

/// Tries to lock the hold request key for the duration of the transaction.
async fn try_lock_hold_key(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    lock_key: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 6830))")
        .bind(lock_key)
        .fetch_one(&mut **tx)
        .await
}

/// Loads the immutable configuration of a provisioned session.
async fn load_session_configuration(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar("SELECT configuration FROM inventory WHERE session_id = $1")
        .bind(session)
        .fetch_optional(&mut **tx)
        .await
}

/// Loads the original hold response and requested seats while the request key is valid (L11).
async fn find_previous_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    customer: &str,
    key: &str,
) -> Result<Option<(Vec<String>, Value)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT h.seat_ids, h.response
         FROM hold_idempotency AS i
         JOIN holds AS h ON h.session_id = i.session_id AND h.id = i.hold_id
         WHERE i.session_id = $1
           AND i.customer_id = $2
           AND i.request_key = $3
           AND i.expires_at > clock_timestamp()",
    )
    .bind(session)
    .bind(customer)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await
}

/// Records the hold for retries within 24 hours.
/// The caller holds the request-key lock and checks for a valid replay before calling this.
async fn save_hold_idempotency(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    customer: &str,
    key: &str,
    hold_id: i64,
    created_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO hold_idempotency (
             session_id, customer_id, request_key, hold_id, expires_at
         )
         VALUES ($1, $2, $3, $4, $5::timestamptz + interval '24 hours')
         ON CONFLICT (session_id, customer_id, request_key)
         DO UPDATE SET
             hold_id = EXCLUDED.hold_id,
             expires_at = EXCLUDED.expires_at",
    )
    .bind(session)
    .bind(customer)
    .bind(key)
    .bind(hold_id)
    .bind(created_at)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

/// Reads the current PostgreSQL time for the hold's sales and expiry checks.
async fn database_time(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<DateTime<Utc>, sqlx::Error> {
    sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut **tx)
        .await
}

/// Checks whether any requested seat has an active claim.
async fn any_seat_claimed(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    requested: &[String],
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM seat_claims WHERE session_id=$1
         AND seat_id=ANY($2) AND (expires_at IS NULL OR expires_at > $3))",
    )
    .bind(session)
    .bind(requested)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
}

/// Counts seats in the customer's unexpired, unconverted holds for the session.
async fn active_hold_seat_count(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    customer: &str,
    now: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT COALESCE(sum(cardinality(seat_ids)),0) FROM holds
         WHERE session_id=$1 AND customer_id=$2 AND NOT converted AND expires_at > $3",
    )
    .bind(session)
    .bind(customer)
    .bind(now)
    .fetch_one(&mut **tx)
    .await
}

/// Inserts the hold and returns its generated ID.
async fn insert_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    customer: &str,
    key: &str,
    expiry: DateTime<Utc>,
    requested: &[String],
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "INSERT INTO holds (session_id, customer_id, request_key, expires_at, seat_ids)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(session)
    .bind(customer)
    .bind(key)
    .bind(expiry)
    .bind(requested)
    .fetch_one(&mut **tx)
    .await
}

/// Replaces expired claims for the requested seats with claims for the new hold.
async fn reserve_seats_for_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    requested: &[String],
    hold_id: i64,
    now: DateTime<Utc>,
    expiry: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "DELETE FROM seat_claims
         WHERE session_id=$1 AND seat_id=ANY($2) AND expires_at <= $3",
    )
    .bind(session)
    .bind(requested)
    .bind(now)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO seat_claims (session_id, seat_id, hold_id, expires_at)
         SELECT $1, unnest($2::text[]), $3, $4",
    )
    .bind(session)
    .bind(requested)
    .bind(hold_id)
    .bind(expiry)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

/// Stores the original hold response for future retries.
async fn save_hold_response(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: i64,
    response: &Value,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE holds SET response=$2 WHERE id=$1")
        .bind(id)
        .bind(response)
        .execute(&mut **tx)
        .await?;

    Ok(())
}

fn seat_texts(seats: &[SeatId]) -> Vec<String> {
    seats.iter().map(|seat| seat.as_str().to_owned()).collect()
}

impl HoldReader for PgPool {
    async fn find_hold(
        &self,
        hold: HoldId,
        customer: &CustomerId,
    ) -> Result<Option<Hold>, ServiceError> {
        find_hold(self, hold.number(), customer.as_str())
            .await?
            .map(|(snapshot, expires_at, checked_at, converted)| {
                hold_in_state(snapshot, expires_at, checked_at, converted)
            })
            .transpose()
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
        let lock_key = format!("{session}:{customer}:{key}");
        Ok(try_lock_hold_key(self, &lock_key).await?)
    }

    async fn load_session_configuration(
        &mut self,
        session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError> {
        load_session_configuration(self, session.as_str())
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
        let Some((seats, snapshot)) =
            find_previous_hold(self, session.as_str(), customer.as_str(), &key.to_string()).await?
        else {
            return Ok(None);
        };
        // A replay returns the hold as it was created, as the first answer did (L11)
        let hold = decode(snapshot, "hold")?;
        Ok(Some((
            seats
                .into_iter()
                .map(SeatId::new)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| corrupt("seat ID"))?,
            hold,
        )))
    }

    async fn current_time(&mut self) -> Result<DateTime<Utc>, ServiceError> {
        Ok(database_time(self).await?)
    }

    async fn any_seat_claimed(
        &mut self,
        session: &SessionId,
        requested: &[SeatId],
        now: DateTime<Utc>,
    ) -> Result<bool, ServiceError> {
        Ok(any_seat_claimed(self, session.as_str(), &seat_texts(requested), now).await?)
    }

    async fn active_hold_seat_count(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        now: DateTime<Utc>,
    ) -> Result<i64, ServiceError> {
        Ok(active_hold_seat_count(self, session.as_str(), customer.as_str(), now).await?)
    }

    async fn insert_hold(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
        expiry: DateTime<Utc>,
        requested: &[SeatId],
    ) -> Result<HoldId, ServiceError> {
        let id = insert_hold(
            self,
            session.as_str(),
            customer.as_str(),
            &key.to_string(),
            expiry,
            &seat_texts(requested),
        )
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
        Ok(reserve_seats_for_hold(
            self,
            session.as_str(),
            &seat_texts(requested),
            hold.number(),
            now,
            expiry,
        )
        .await?)
    }

    async fn save_hold(&mut self, hold: &Hold) -> Result<(), ServiceError> {
        Ok(save_hold_response(self, hold.hold_id.number(), &encode(hold)?).await?)
    }

    async fn save_hold_idempotency(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
        hold: HoldId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        Ok(save_hold_idempotency(
            self,
            session.as_str(),
            customer.as_str(),
            &key.to_string(),
            hold.number(),
            created_at,
        )
        .await?)
    }

    async fn commit(self) -> Result<(), ServiceError> {
        Ok(sqlx::Transaction::commit(self).await?)
    }
}
