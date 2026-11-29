//! PostgreSQL queries for Inventory & Orders.
//! Operations that participate in a transaction use the caller's transaction.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;

use crate::service::{
    HoldTransaction, HoldTransactions, OrderTransaction, OrderTransactions, ServiceError,
};

impl From<sqlx::Error> for crate::service::ServiceError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(Box::new(error))
    }
}

/// Loads the stored configuration for a session, if it exists.
pub(crate) async fn configuration(
    db: &PgPool,
    id: &str,
) -> std::result::Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar("SELECT configuration FROM inventory WHERE session_id = $1")
        .bind(id)
        .fetch_optional(db)
        .await
}

/// Returns seats with an unexpired hold or a claim assigned to an order.
/// A claim with no expiry remains reserved after the original hold expires.
pub(crate) async fn claimed_seats(
    db: &PgPool,
    id: &str,
) -> std::result::Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT seat_id FROM seat_claims
         WHERE session_id = $1 AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(id)
    .fetch_all(db)
    .await
}

/// Returns true if a new configuration was inserted for the session.
pub(crate) async fn insert_configuration(
    db: &PgPool,
    id: &str,
    data: &Value,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO inventory (session_id, configuration)
         VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(data)
    .execute(db)
    .await?;

    Ok(result.rows_affected() == 1)
}

impl crate::service::InventoryStore for PgPool {
    async fn configuration(
        &self,
        session_id: &str,
    ) -> Result<Option<Value>, crate::service::ServiceError> {
        Ok(configuration(self, session_id).await?)
    }

    async fn insert_configuration(
        &self,
        session_id: &str,
        data: &Value,
    ) -> Result<bool, crate::service::ServiceError> {
        Ok(insert_configuration(self, session_id, data).await?)
    }

    async fn claimed_seats(
        &self,
        session_id: &str,
    ) -> Result<Vec<String>, crate::service::ServiceError> {
        Ok(claimed_seats(self, session_id).await?)
    }
}

/// Loads the owner's hold response together with its expiry and conversion flags.
pub(crate) async fn find_hold(
    db: &PgPool,
    id: i64,
    owner: &str,
) -> Result<Option<(Value, bool, bool)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT response, expires_at <= now(), converted
         FROM holds WHERE id=$1 AND customer_id=$2",
    )
    .bind(id)
    .bind(owner)
    .fetch_optional(db)
    .await
}

impl crate::service::HoldReader for PgPool {
    async fn find_hold(
        &self,
        hold_id: i64,
        customer: &str,
    ) -> Result<Option<(Value, bool, bool)>, crate::service::ServiceError> {
        Ok(find_hold(self, hold_id, customer).await?)
    }
}

/// Loads the stored order response for the given customer and order ID.
pub(crate) async fn find_order(
    db: &PgPool,
    id: i64,
    customer: &str,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar("SELECT response FROM orders WHERE id=$1 AND customer_id=$2")
        .bind(id)
        .bind(customer)
        .fetch_optional(db)
        .await
}

impl crate::service::OrderReader for PgPool {
    async fn find_order(
        &self,
        order_id: i64,
        customer: &str,
    ) -> Result<Option<Value>, crate::service::ServiceError> {
        Ok(find_order(self, order_id, customer).await?)
    }
}

/// Tries to lock the hold request key for the duration of the transaction.
pub(crate) async fn try_lock_hold_key(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    lock_key: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 6830))")
        .bind(lock_key)
        .fetch_one(&mut **tx)
        .await
}

/// Locks the session row shared by hold and order creation before seat claims change (L19).
pub(crate) async fn lock_session_configuration(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar("SELECT configuration FROM inventory WHERE session_id=$1 FOR UPDATE")
        .bind(session)
        .fetch_optional(&mut **tx)
        .await
}

/// Loads the original hold response and requested seats while the request key is valid (L11).
pub(crate) async fn find_previous_hold(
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
pub(crate) async fn save_hold_idempotency(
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
pub(crate) async fn database_time(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<DateTime<Utc>, sqlx::Error> {
    sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut **tx)
        .await
}

/// Checks whether any requested seat has an active claim.
pub(crate) async fn any_seat_claimed(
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
pub(crate) async fn active_hold_seat_count(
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
pub(crate) async fn insert_hold(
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
pub(crate) async fn reserve_seats_for_hold(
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
pub(crate) async fn save_hold_response(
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

/// Tries to lock the order request key for the duration of the transaction.
pub(crate) async fn try_lock_order_key(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    lock_key: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 6831))")
        .bind(lock_key)
        .fetch_one(&mut **tx)
        .await
}

/// Loads the original order ID and its hold ID while the request key is valid (L11).
pub(crate) async fn find_previous_order(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    customer: &str,
    key: &str,
) -> Result<Option<(i64, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT o.id, o.hold_id
         FROM order_idempotency AS i
         JOIN orders AS o ON o.id = i.order_id
         WHERE i.customer_id = $1
           AND i.request_key = $2
           AND i.expires_at > clock_timestamp()",
    )
    .bind(customer)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await
}

/// Records the order for retries within 24 hours.
/// The caller holds the request-key lock and checks for a valid replay before calling this.
pub(crate) async fn save_order_idempotency(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    customer: &str,
    key: &str,
    order_id: i64,
    created_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO order_idempotency (
             customer_id, request_key, order_id, expires_at
         )
         VALUES ($1, $2, $3, $4::timestamptz + interval '24 hours')
         ON CONFLICT (customer_id, request_key)
         DO UPDATE SET
             order_id = EXCLUDED.order_id,
             expires_at = EXCLUDED.expires_at",
    )
    .bind(customer)
    .bind(key)
    .bind(order_id)
    .bind(created_at)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

/// Removes expired request keys to bound storage while retaining their holds and orders (L11).
/// Replay lookups enforce the expiry even between cleanup runs.
pub(crate) async fn purge_expired_idempotency_keys(db: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;

    sqlx::query("DELETE FROM hold_idempotency WHERE expires_at <= now()")
        .execute(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM order_idempotency WHERE expires_at <= now()")
        .execute(&mut *tx)
        .await?;

    tx.commit().await
}

/// Locks the session row associated with a hold owned by the customer.
pub(crate) async fn lock_session_for_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    hold_id: i64,
    customer: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT i.session_id FROM inventory i JOIN holds h ON h.session_id=i.session_id
         WHERE h.id=$1 AND h.customer_id=$2 FOR UPDATE OF i",
    )
    .bind(hold_id)
    .bind(customer)
    .fetch_optional(&mut **tx)
    .await
}

/// Reads the hold response and its expiry and conversion flags after the session is locked.
pub(crate) async fn read_locked_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    hold_id: i64,
) -> Result<(Value, bool, bool), sqlx::Error> {
    sqlx::query_as(
        "SELECT response, expires_at <= clock_timestamp(), converted FROM holds WHERE id=$1",
    )
    .bind(hold_id)
    .fetch_one(&mut **tx)
    .await
}

/// Inserts the order and returns its generated ID and the current database time.
pub(crate) async fn insert_order(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    hold_id: i64,
    customer: &str,
    key: &str,
) -> Result<(i64, DateTime<Utc>), sqlx::Error> {
    sqlx::query_as(
        "INSERT INTO orders (hold_id, customer_id, request_key)
         VALUES ($1, $2, $3) RETURNING id, clock_timestamp()",
    )
    .bind(hold_id)
    .bind(customer)
    .bind(key)
    .fetch_one(&mut **tx)
    .await
}

/// Stores the order response, converts the hold, and queues payment initiation.
/// Clears the seat claim expiry so the original hold deadline cannot free the seats.
pub(crate) async fn save_order_and_convert_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i64,
    order: &Value,
    session: &str,
    hold_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE orders SET response=$2 WHERE id=$1")
        .bind(order_id)
        .bind(order)
        .execute(&mut **tx)
        .await?;

    sqlx::query("UPDATE holds SET converted=true WHERE id=$1")
        .bind(hold_id)
        .execute(&mut **tx)
        .await?;

    sqlx::query("UPDATE seat_claims SET expires_at=NULL WHERE session_id=$1 AND hold_id=$2")
        .bind(session)
        .bind(hold_id)
        .execute(&mut **tx)
        .await?;

    sqlx::query("INSERT INTO start_payment_tasks (order_id) VALUES ($1)")
        .bind(order_id)
        .execute(&mut **tx)
        .await?;

    Ok(())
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
        session: &str,
        customer: &str,
        key: &str,
    ) -> Result<bool, ServiceError> {
        let lock_key = format!("{session}:{customer}:{key}");
        Ok(try_lock_hold_key(self, &lock_key).await?)
    }

    async fn lock_session_configuration(
        &mut self,
        session: &str,
    ) -> Result<Option<Value>, ServiceError> {
        Ok(lock_session_configuration(self, session).await?)
    }

    async fn find_previous_hold(
        &mut self,
        session: &str,
        customer: &str,
        key: &str,
    ) -> Result<Option<(Vec<String>, Value)>, ServiceError> {
        Ok(find_previous_hold(self, session, customer, key).await?)
    }

    async fn current_time(&mut self) -> Result<DateTime<Utc>, ServiceError> {
        Ok(database_time(self).await?)
    }

    async fn any_seat_claimed(
        &mut self,
        session: &str,
        requested: &[String],
        now: DateTime<Utc>,
    ) -> Result<bool, ServiceError> {
        Ok(any_seat_claimed(self, session, requested, now).await?)
    }

    async fn active_hold_seat_count(
        &mut self,
        session: &str,
        customer: &str,
        now: DateTime<Utc>,
    ) -> Result<i64, ServiceError> {
        Ok(active_hold_seat_count(self, session, customer, now).await?)
    }

    async fn insert_hold(
        &mut self,
        session: &str,
        customer: &str,
        key: &str,
        expiry: DateTime<Utc>,
        requested: &[String],
    ) -> Result<i64, ServiceError> {
        Ok(insert_hold(self, session, customer, key, expiry, requested).await?)
    }

    async fn reserve_seats_for_hold(
        &mut self,
        session: &str,
        requested: &[String],
        hold_id: i64,
        now: DateTime<Utc>,
        expiry: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        Ok(reserve_seats_for_hold(self, session, requested, hold_id, now, expiry).await?)
    }

    async fn save_hold_response(
        &mut self,
        hold_id: i64,
        response: &Value,
    ) -> Result<(), ServiceError> {
        Ok(save_hold_response(self, hold_id, response).await?)
    }

    async fn save_hold_idempotency(
        &mut self,
        session: &str,
        customer: &str,
        key: &str,
        hold_id: i64,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        Ok(save_hold_idempotency(self, session, customer, key, hold_id, created_at).await?)
    }

    async fn commit(self) -> Result<(), ServiceError> {
        Ok(sqlx::Transaction::commit(self).await?)
    }
}

impl OrderTransactions for PgPool {
    type Transaction = sqlx::Transaction<'static, sqlx::Postgres>;

    async fn begin_order(&self) -> Result<Self::Transaction, ServiceError> {
        Ok(self.begin().await?)
    }
}

impl OrderTransaction for sqlx::Transaction<'static, sqlx::Postgres> {
    async fn try_lock_request(&mut self, customer: &str, key: &str) -> Result<bool, ServiceError> {
        let lock_key = format!("{customer}:{key}");
        Ok(try_lock_order_key(self, &lock_key).await?)
    }

    async fn find_previous_order(
        &mut self,
        customer: &str,
        key: &str,
    ) -> Result<Option<(i64, i64)>, ServiceError> {
        Ok(find_previous_order(self, customer, key).await?)
    }

    async fn lock_session_for_hold(
        &mut self,
        hold_id: i64,
        customer: &str,
    ) -> Result<Option<String>, ServiceError> {
        Ok(lock_session_for_hold(self, hold_id, customer).await?)
    }

    async fn read_locked_hold(
        &mut self,
        hold_id: i64,
    ) -> Result<(Value, bool, bool), ServiceError> {
        Ok(read_locked_hold(self, hold_id).await?)
    }

    async fn insert_order(
        &mut self,
        hold_id: i64,
        customer: &str,
        key: &str,
    ) -> Result<(i64, DateTime<Utc>), ServiceError> {
        Ok(insert_order(self, hold_id, customer, key).await?)
    }

    async fn save_order_and_convert_hold(
        &mut self,
        order_id: i64,
        order: &Value,
        session: &str,
        hold_id: i64,
    ) -> Result<(), ServiceError> {
        Ok(save_order_and_convert_hold(self, order_id, order, session, hold_id).await?)
    }

    async fn save_order_idempotency(
        &mut self,
        customer: &str,
        key: &str,
        order_id: i64,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        Ok(save_order_idempotency(self, customer, key, order_id, created_at).await?)
    }

    async fn commit(self) -> Result<(), ServiceError> {
        Ok(sqlx::Transaction::commit(self).await?)
    }
}
