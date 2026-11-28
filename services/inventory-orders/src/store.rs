//! PostgreSQL queries for Inventory & Orders.
//! Operations that participate in a transaction use the caller's transaction.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;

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

/// Locks the session row before checking or changing seat reservations.
pub(crate) async fn lock_session_configuration(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar("SELECT configuration FROM inventory WHERE session_id=$1 FOR UPDATE")
        .bind(session)
        .fetch_optional(&mut **tx)
        .await
}

/// Finds the requested seats and original response for a repeated hold request.
pub(crate) async fn find_previous_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    customer: &str,
    key: &str,
) -> Result<Option<(Vec<String>, Value)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT seat_ids, response FROM holds
         WHERE session_id=$1 AND customer_id=$2 AND request_key=$3",
    )
    .bind(session)
    .bind(customer)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await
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

/// Finds the existing order and its hold for a repeated checkout request.
pub(crate) async fn find_previous_order(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    customer: &str,
    key: &str,
) -> Result<Option<(i64, i64)>, sqlx::Error> {
    sqlx::query_as("SELECT id, hold_id FROM orders WHERE customer_id=$1 AND request_key=$2")
        .bind(customer)
        .bind(key)
        .fetch_optional(&mut **tx)
        .await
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
