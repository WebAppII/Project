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

/// Tries to lock the order request key for the duration of the transaction.
async fn try_lock_order_key(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    lock_key: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 6831))")
        .bind(lock_key)
        .fetch_one(&mut **tx)
        .await
}

/// Loads the original order ID and its hold ID while the request key is valid (L11).
async fn find_previous_order(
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
async fn save_order_idempotency(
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

/// Finds the session and seats of a hold owned by the customer.
async fn find_hold_basket(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    hold_id: i64,
    customer: &str,
) -> Result<Option<(String, Vec<String>)>, sqlx::Error> {
    sqlx::query_as("SELECT session_id, seat_ids FROM holds WHERE id = $1 AND customer_id = $2")
        .bind(hold_id)
        .bind(customer)
        .fetch_optional(&mut **tx)
        .await
}

/// Reads the hold after the basket locks are held (L19).
async fn read_locked_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    hold_id: i64,
) -> Result<(Value, DateTime<Utc>, DateTime<Utc>, bool), sqlx::Error> {
    sqlx::query_as(
        "SELECT response, expires_at, clock_timestamp(), converted FROM holds WHERE id=$1",
    )
    .bind(hold_id)
    .fetch_one(&mut **tx)
    .await
}

/// Inserts the order and returns its generated ID and the current database time.
async fn insert_order(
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
async fn save_order_and_convert_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    order_id: i64,
    order: &Value,
    session: &str,
    hold_id: i64,
    correlation_id: &str,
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

    // Persist the originating request ID with the task in the order transaction (L19, L25).
    sqlx::query("INSERT INTO start_payment_tasks (order_id, correlation_id) VALUES ($1, $2)")
        .bind(order_id)
        .bind(correlation_id)
        .execute(&mut **tx)
        .await?;

    Ok(())
}

// ------------------------------------------------------------ ports on PostgreSQL (L15, L17)
//
// The queries above work on columns; the implementations below translate between rows and the
// domain types of the ports. A stored snapshot that does not parse is a fault of this service.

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
                sqlx::query_scalar::<_, Value>("SELECT response FROM orders WHERE id = $1")
                    .bind(order.number())
                    .fetch_optional(self)
                    .await?
            }
        };
        row.map(|stored| decode(stored, "order")).transpose()
    }
}

impl OrderTransactions for PgPool {
    type Transaction = sqlx::Transaction<'static, sqlx::Postgres>;

    async fn begin_order(&self) -> Result<Self::Transaction, ServiceError> {
        Ok(self.begin().await?)
    }
}

impl OrderTransaction for sqlx::Transaction<'static, sqlx::Postgres> {
    async fn try_lock_request(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<bool, ServiceError> {
        let lock_key = format!("{customer}:{key}");
        Ok(try_lock_order_key(self, &lock_key).await?)
    }

    async fn find_previous_order(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<Option<(OrderId, HoldId)>, ServiceError> {
        let Some((order, hold)) =
            find_previous_order(self, customer.as_str(), &key.to_string()).await?
        else {
            return Ok(None);
        };
        Ok(Some((
            OrderId::new(order).ok_or_else(|| corrupt("order ID"))?,
            HoldId::new(hold).ok_or_else(|| corrupt("hold ID"))?,
        )))
    }

    async fn find_hold_basket(
        &mut self,
        hold: HoldId,
        customer: &CustomerId,
    ) -> Result<Option<(SessionId, Vec<SeatId>)>, ServiceError> {
        let Some((session, seats)) =
            find_hold_basket(self, hold.number(), customer.as_str()).await?
        else {
            return Ok(None);
        };
        Ok(Some((
            SessionId::new(session).ok_or_else(|| corrupt("session ID"))?,
            seats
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
        let (snapshot, expires_at, checked_at, converted) =
            read_locked_hold(self, hold.number()).await?;
        hold_in_state(snapshot, expires_at, checked_at, converted)
    }

    async fn insert_order(
        &mut self,
        hold: HoldId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<(OrderId, DateTime<Utc>), ServiceError> {
        let (id, now) =
            insert_order(self, hold.number(), customer.as_str(), &key.to_string()).await?;
        Ok((OrderId::new(id).ok_or_else(|| corrupt("order ID"))?, now))
    }

    async fn save_order_and_convert_hold(
        &mut self,
        order: &Order,
        correlation_id: &str,
    ) -> Result<(), ServiceError> {
        Ok(save_order_and_convert_hold(
            self,
            order.order_id.number(),
            &encode(order)?,
            order.session_id.as_str(),
            order.hold_id.number(),
            correlation_id,
        )
        .await?)
    }

    async fn save_order_idempotency(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
        order: OrderId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        Ok(save_order_idempotency(
            self,
            customer.as_str(),
            &key.to_string(),
            order.number(),
            created_at,
        )
        .await?)
    }

    async fn commit(self) -> Result<(), ServiceError> {
        Ok(sqlx::Transaction::commit(self).await?)
    }
}
