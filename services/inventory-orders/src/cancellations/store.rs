//! PostgreSQL adapter for order cancellations (L17, L19).

use super::ports::{CancellationReader, CancellationTransaction, CancellationTransactions};
use crate::domain::{
    Cancellation, CancellationId, Order, OrderId, ReadScope, RequestKey, SessionId,
};
use crate::service::{ServiceError, corrupt};
use crate::store::{decode, encode};
use chrono::{DateTime, Utc};
use sqlx::PgPool;

// -----------------------------------------------------------------------------
// Cancellation row mapping (L15, L17)
// -----------------------------------------------------------------------------

/// PostgreSQL representation of a stored cancellation.
struct CancellationRow {
    id: i64,
    order_id: i64,
    reason: String,
    state: String,
    seats_released: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<CancellationRow> for Cancellation {
    type Error = ServiceError;

    fn try_from(row: CancellationRow) -> Result<Self, Self::Error> {
        Ok(Self {
            cancellation_id: CancellationId::new(row.id)
                .ok_or_else(|| corrupt("cancellation ID"))?,
            order_id: OrderId::new(row.order_id).ok_or_else(|| corrupt("order ID"))?,
            reason: row.reason,
            state: decode(serde_json::Value::String(row.state), "cancellation state")?,
            seats_released: row.seats_released,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

// -----------------------------------------------------------------------------
// Cancellation lookup (L17, L24)
// -----------------------------------------------------------------------------

impl CancellationReader for PgPool {
    /// Restrict customer reads to orders they own.
    /// Administrators may read cancellations for any order.
    async fn find_cancellation(
        &self,
        order: OrderId,
        scope: &ReadScope,
    ) -> Result<Option<Cancellation>, ServiceError> {
        let customer = match scope {
            ReadScope::Own(customer) => Some(customer.as_str()),
            ReadScope::All => None,
        };

        let row = sqlx::query_as!(
            CancellationRow,
            r#"
            SELECT
                c.id,
                c.order_id,
                c.reason,
                c.state,
                c.seats_released,
                c.created_at,
                c.updated_at
            FROM order_cancellations c
            JOIN orders o ON o.id = c.order_id
            WHERE c.order_id = $1
              AND ($2::text IS NULL OR o.customer_id = $2)
            "#,
            order.number(),
            customer,
        )
        .fetch_optional(self)
        .await?;

        row.map(Cancellation::try_from).transpose()
    }
}

// -----------------------------------------------------------------------------
// Local cancellation transactions (L11, L19)
// -----------------------------------------------------------------------------

impl CancellationTransactions for PgPool {
    type Transaction = sqlx::Transaction<'static, sqlx::Postgres>;

    async fn begin_cancellation(&self) -> Result<Self::Transaction, ServiceError> {
        Ok(self.begin().await?)
    }
}

impl CancellationTransaction for sqlx::Transaction<'static, sqlx::Postgres> {
    async fn try_lock_request(
        &mut self,
        caller_id: &str,
        key: &RequestKey,
    ) -> Result<bool, ServiceError> {
        // Use a separate lock namespace from hold and order creation.
        let lock_key = format!("{caller_id}:{key}");
        Ok(sqlx::query_scalar!(
            r#"SELECT pg_try_advisory_xact_lock(hashtextextended($1, 6832)) AS "locked!""#,
            lock_key
        )
        .fetch_one(&mut **self)
        .await?)
    }

    async fn find_previous_cancellation(
        &mut self,
        caller_id: &str,
        key: &RequestKey,
    ) -> Result<Option<Cancellation>, ServiceError> {
        let snapshot = sqlx::query_scalar!(
            "SELECT response FROM cancellation_idempotency
             WHERE caller_id = $1 AND request_key = $2 AND expires_at > clock_timestamp()",
            caller_id,
            key.to_string()
        )
        .fetch_optional(&mut **self)
        .await?;
        snapshot
            .map(|value| decode(value, "cancellation response"))
            .transpose()
    }

    async fn lock_order(
        &mut self,
        order: OrderId,
        scope: &ReadScope,
    ) -> Result<Option<Order>, ServiceError> {
        let owner = match scope {
            ReadScope::Own(customer) => Some(customer.as_str()),
            ReadScope::All => None,
        };
        let snapshot = sqlx::query_scalar!(
            "SELECT response FROM orders
             WHERE id = $1 AND ($2::text IS NULL OR customer_id = $2)
             FOR UPDATE",
            order.number(),
            owner
        )
        .fetch_optional(&mut **self)
        .await?;
        snapshot.map(|value| decode(value, "order")).transpose()
    }

    async fn session_start(&mut self, session: &SessionId) -> Result<DateTime<Utc>, ServiceError> {
        sqlx::query_scalar!(
            r#"SELECT (configuration ->> 'startsAt')::timestamptz AS "starts_at?"
               FROM inventory WHERE session_id = $1"#,
            session.as_str()
        )
        .fetch_optional(&mut **self)
        .await?
        .flatten()
        .ok_or_else(|| corrupt("session start"))
    }

    async fn current_time(&mut self) -> Result<DateTime<Utc>, ServiceError> {
        // Check the deadline after acquiring the order lock.
        Ok(sqlx::query_scalar!(r#"SELECT clock_timestamp() AS "now!""#)
            .fetch_one(&mut **self)
            .await?)
    }

    async fn cancellation_exists(&mut self, order: OrderId) -> Result<bool, ServiceError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS(SELECT 1 FROM order_cancellations WHERE order_id = $1) AS "present!""#,
            order.number()
        )
        .fetch_one(&mut **self)
        .await?)
    }

    async fn insert_cancellation(
        &mut self,
        order: OrderId,
        caller_id: &str,
        reason: &str,
        correlation_id: &str,
        created_at: DateTime<Utc>,
    ) -> Result<CancellationId, ServiceError> {
        let number = sqlx::query_scalar!(
            "INSERT INTO order_cancellations
             (order_id, requested_by, reason, correlation_id, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $5)
             ON CONFLICT (order_id) DO NOTHING RETURNING id",
            order.number(),
            caller_id,
            reason,
            correlation_id,
            created_at
        )
        .fetch_optional(&mut **self)
        .await?
        .ok_or(ServiceError::CancellationAlreadyRequested)?;
        CancellationId::new(number).ok_or_else(|| corrupt("cancellation ID"))
    }

    async fn save_order(&mut self, order: &Order) -> Result<(), ServiceError> {
        let snapshot = encode(order)?;
        let result = sqlx::query!(
            "UPDATE orders SET response = $1 WHERE id = $2 AND customer_id = $3",
            snapshot,
            order.order_id.number(),
            order.customer_id.as_str()
        )
        .execute(&mut **self)
        .await?;
        if result.rows_affected() != 1 {
            return Err(ServiceError::OrderNotFound);
        }
        Ok(())
    }

    async fn save_cancellation_idempotency(
        &mut self,
        caller_id: &str,
        key: &RequestKey,
        cancellation: &Cancellation,
    ) -> Result<(), ServiceError> {
        // Never replace a live response, even if a caller missed the replay check.
        let snapshot = encode(cancellation)?;
        let result = sqlx::query!(
            "INSERT INTO cancellation_idempotency
             (caller_id, request_key, cancellation_id, response, expires_at)
             VALUES ($1, $2, $3, $4, $5::timestamptz + interval '24 hours')
             ON CONFLICT (caller_id, request_key) DO UPDATE SET
                 cancellation_id = EXCLUDED.cancellation_id,
                 response = EXCLUDED.response,
                 expires_at = EXCLUDED.expires_at
             WHERE cancellation_idempotency.expires_at <= clock_timestamp()",
            caller_id,
            key.to_string(),
            cancellation.cancellation_id.number(),
            snapshot,
            cancellation.created_at
        )
        .execute(&mut **self)
        .await?;
        if result.rows_affected() != 1 {
            return Err(ServiceError::CancellationKeyReused);
        }
        Ok(())
    }

    async fn rollback(self) -> Result<(), ServiceError> {
        Ok(sqlx::Transaction::rollback(self).await?)
    }

    async fn commit(self) -> Result<(), ServiceError> {
        Ok(sqlx::Transaction::commit(self).await?)
    }
}
