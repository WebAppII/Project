//! PostgreSQL adapter for orders (L17, L19).

use crate::domain::{
    CustomerId, Hold, HoldId, Order, OrderId, ReadScope, RequestKey, SeatId, SessionId,
};
use crate::orders::ports::{OrderReader, OrderTransaction, OrderTransactions};
use crate::service::{ServiceError, corrupt};
use crate::store::{decode, encode, hold_in_state, lock_basket};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;

// -----------------------------------------------------------------------------
// PostgreSQL row mapping (L17)
// -----------------------------------------------------------------------------

struct ReplayRow {
    id: i64,
    hold_id: i64,
}

struct HoldBasketRow {
    session_id: String,
    seat_ids: Vec<String>,
}

struct HoldRow {
    response: Value,
    expires_at: DateTime<Utc>,
    checked_at: DateTime<Utc>,
    converted: bool,
    released: bool,
}

struct InsertedOrderRow {
    id: i64,
    created_at: DateTime<Utc>,
}

// -----------------------------------------------------------------------------
// Order lookup (L24)
// -----------------------------------------------------------------------------

/// Loads the stored order response for the given customer and order ID.
pub(crate) async fn find_order(
    db: &PgPool,
    id: i64,
    customer: &str,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT response FROM orders WHERE id=$1 AND customer_id=$2",
        id,
        customer
    )
    .fetch_optional(db)
    .await
}

impl OrderReader for PgPool {
    async fn find_order(
        &self,
        order: OrderId,
        scope: &ReadScope,
    ) -> Result<Option<Order>, ServiceError> {
        // Filter by owner in SQL unless the verified scope grants access to all orders (L24).
        let row = match scope {
            ReadScope::Own(customer) => find_order(self, order.number(), customer.as_str()).await?,
            ReadScope::All => {
                sqlx::query_scalar!("SELECT response FROM orders WHERE id = $1", order.number())
                    .fetch_optional(self)
                    .await?
            }
        };
        row.map(|stored| decode(stored, "order")).transpose()
    }
}

// -----------------------------------------------------------------------------
// Transaction management (L15, L19)
// -----------------------------------------------------------------------------

impl OrderTransactions for PgPool {
    type Transaction = sqlx::Transaction<'static, sqlx::Postgres>;

    async fn begin_order(&self) -> Result<Self::Transaction, ServiceError> {
        Ok(self.begin().await?)
    }
}

// -----------------------------------------------------------------------------
// Transactional order operations (L19)
// -----------------------------------------------------------------------------

impl OrderTransaction for sqlx::Transaction<'static, sqlx::Postgres> {
    async fn try_lock_request(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<bool, ServiceError> {
        let lock_key = format!("{customer}:{key}");

        // Refuse concurrent attempts with the same customer and key (L11, L19).
        Ok(sqlx::query_scalar!(
            r#"SELECT pg_try_advisory_xact_lock(hashtextextended($1, 6831)) AS "locked!""#,
            lock_key
        )
        .fetch_one(&mut **self)
        .await?)
    }

    async fn find_previous_order(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<Option<(OrderId, HoldId)>, ServiceError> {
        // Replay only while the original key is valid (L11).
        let Some(row) = sqlx::query_as!(
            ReplayRow,
            "SELECT o.id, o.hold_id
         FROM order_idempotency AS i
         JOIN orders AS o ON o.id = i.order_id
         WHERE i.customer_id = $1
           AND i.request_key = $2
           AND i.expires_at > clock_timestamp()",
            customer.as_str(),
            key.to_string()
        )
        .fetch_optional(&mut **self)
        .await?
        else {
            return Ok(None);
        };
        Ok(Some((
            OrderId::new(row.id).ok_or_else(|| corrupt("order ID"))?,
            HoldId::new(row.hold_id).ok_or_else(|| corrupt("hold ID"))?,
        )))
    }

    async fn find_hold_basket(
        &mut self,
        hold: HoldId,
        customer: &CustomerId,
    ) -> Result<Option<(SessionId, Vec<SeatId>)>, ServiceError> {
        // Only the owner may convert a hold into an order (L24).
        let Some(row) = sqlx::query_as!(
            HoldBasketRow,
            "SELECT session_id, seat_ids FROM holds WHERE id = $1 AND customer_id = $2",
            hold.number(),
            customer.as_str()
        )
        .fetch_optional(&mut **self)
        .await?
        else {
            return Ok(None);
        };
        Ok(Some((
            SessionId::new(row.session_id).ok_or_else(|| corrupt("session ID"))?,
            row.seat_ids
                .into_iter()
                .map(SeatId::new)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| corrupt("seat ID"))?,
        )))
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

    async fn read_locked_hold(&mut self, hold: HoldId) -> Result<Hold, ServiceError> {
        // Check the hold state using database time after acquiring
        // the basket locks (L16, L19).
        let row = sqlx::query_as!(
            HoldRow,
            r#"SELECT response, expires_at, clock_timestamp() AS "checked_at!",
                  converted, released
           FROM holds
           WHERE id=$1"#,
            hold.number()
        )
        .fetch_one(&mut **self)
        .await?;

        hold_in_state(
            row.response,
            row.expires_at,
            row.checked_at,
            row.converted,
            row.released,
        )
    }

    async fn insert_order(
        &mut self,
        hold: HoldId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<(OrderId, DateTime<Utc>), ServiceError> {
        let row = sqlx::query_as!(
            InsertedOrderRow,
            r#"INSERT INTO orders (hold_id, customer_id, request_key)
         VALUES ($1, $2, $3) RETURNING id, clock_timestamp() AS "created_at!""#,
            hold.number(),
            customer.as_str(),
            key.to_string()
        )
        .fetch_one(&mut **self)
        .await?;
        Ok((
            OrderId::new(row.id).ok_or_else(|| corrupt("order ID"))?,
            row.created_at,
        ))
    }

    async fn save_order_and_convert_hold(
        &mut self,
        order: &Order,
        correlation_id: &str,
    ) -> Result<(), ServiceError> {
        let order_id = order.order_id.number();
        let hold_id = order.hold_id.number();
        let snapshot = encode(order)?;

        sqlx::query!(
            "UPDATE orders SET response=$2 WHERE id=$1",
            order_id,
            snapshot
        )
        .execute(&mut **self)
        .await?;

        sqlx::query!("UPDATE holds SET converted=true WHERE id=$1", hold_id)
            .execute(&mut **self)
            .await?;

        // The original hold deadline must no longer release the ordered seats.
        let promoted = sqlx::query!(
            "UPDATE seat_claims SET expires_at=NULL WHERE session_id=$1 AND hold_id=$2",
            order.session_id.as_str(),
            hold_id
        )
        .execute(&mut **self)
        .await?;

        // A stale or incomplete basket must roll back the entire checkout (L29).
        if promoted.rows_affected() != order.items.len() as u64 {
            return Err(ServiceError::HoldInactive);
        }

        // Persist the original request ID with the payment task in this transaction (L19, L25).
        sqlx::query!(
            "INSERT INTO start_payment_tasks (order_id, correlation_id) VALUES ($1, $2)",
            order_id,
            correlation_id
        )
        .execute(&mut **self)
        .await?;

        Ok(())
    }

    async fn save_order_idempotency(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
        order: OrderId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        // Replace an expired key only after checking for an active replay (L11).
        sqlx::query!(
            "INSERT INTO order_idempotency (
             customer_id, request_key, order_id, expires_at
         )
         VALUES ($1, $2, $3, $4::timestamptz + interval '24 hours')
         ON CONFLICT (customer_id, request_key)
         DO UPDATE SET
             order_id = EXCLUDED.order_id,
             expires_at = EXCLUDED.expires_at",
            customer.as_str(),
            key.to_string(),
            order.number(),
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
// Keyset pagination (L17, L18, L24)
// -----------------------------------------------------------------------------

struct HistoryRow {
    response: Value,
}

impl super::ports::OrderHistory for PgPool {
    async fn page_after(
        &self,
        customer: &CustomerId,
        after: Option<OrderId>,
        count: i64,
    ) -> Result<Option<Vec<Order>>, ServiceError> {
        let owner = customer.as_str();
        let rows = if let Some(id) = after {
            // Resolve the opaque cursor only within the authenticated customer's history.
            let Some(time) = sqlx::query_scalar!(
                r#"SELECT created_at AS "created_at!" FROM orders
                   WHERE customer_id=$1 AND id=$2 AND created_at IS NOT NULL"#,
                owner,
                id.number()
            )
            .fetch_optional(self)
            .await?
            else {
                return Ok(None);
            };
            sqlx::query_as!(
                HistoryRow,
                "SELECT response FROM orders
                 WHERE customer_id=$1 AND created_at IS NOT NULL
                   AND (created_at,id) < ($2,$3)
                 ORDER BY created_at DESC,id DESC LIMIT $4",
                owner,
                time,
                id.number(),
                count
            )
            .fetch_all(self)
            .await?
        } else {
            sqlx::query_as!(
                HistoryRow,
                "SELECT response FROM orders
                 WHERE customer_id=$1 AND created_at IS NOT NULL
                 ORDER BY created_at DESC,id DESC LIMIT $2",
                owner,
                count
            )
            .fetch_all(self)
            .await?
        };
        rows.into_iter()
            .map(|row| decode(row.response, "order"))
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }
}
