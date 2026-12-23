//! Shared PostgreSQL persistence operations for Inventory & Orders (L17, L19).
//!
//! Basket locking borrows the transaction opened by the service layer.
//! Scheduled cleanup owns its transaction (L15, L19).

use crate::domain::{Hold, HoldState};
use crate::service::{ServiceError, corrupt};
use chrono::{DateTime, Utc};
use serde_json::Value;

// -----------------------------------------------------------------------------
// Database error mapping
// -----------------------------------------------------------------------------

impl From<sqlx::Error> for ServiceError {
    fn from(error: sqlx::Error) -> Self {
        // Classify an acquisition timeout separately from query failures (L17).
        match error {
            sqlx::Error::PoolTimedOut => Self::DatabasePoolTimedOut,
            other => Self::Database(Box::new(other)),
        }
    }
}

// -----------------------------------------------------------------------------
// Basket locking
// -----------------------------------------------------------------------------

/// Acquires a transaction-scoped advisory lock for the customer-session
/// pair to protect the active hold limit (L19).
///
/// Acquires row-level locks in ascending seat ID order to prevent
/// deadlocks caused by inconsistent seat lock ordering (L19).
pub(crate) async fn lock_basket(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session: &str,
    customer: &str,
    seats: &[&str],
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext($2))")
        .bind(session)
        .bind(customer)
        .execute(&mut **tx)
        .await?;

    sqlx::query_scalar::<_, String>(
        "SELECT seat_id FROM inventory_seats
         WHERE session_id = $1 AND seat_id = ANY($2)
         ORDER BY seat_id
         FOR NO KEY UPDATE",
    )
    .bind(session)
    .bind(seats)
    .fetch_all(&mut **tx)
    .await?;

    Ok(())
}

// -----------------------------------------------------------------------------
// Idempotency cleanup
// -----------------------------------------------------------------------------

/// Deletes expired keys for holds and orders in one transaction (L11, L19).
/// Replay lookups enforce expiry between cleanup runs.
pub(crate) async fn purge_expired_idempotency_keys(db: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;

    sqlx::query("DELETE FROM hold_idempotency WHERE expires_at <= now()")
        .execute(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM order_idempotency WHERE expires_at <= now()")
        .execute(&mut *tx)
        .await?;

    sqlx::query("DELETE FROM cancellation_idempotency WHERE expires_at <= now()")
        .execute(&mut *tx)
        .await?;

    tx.commit().await
}

// -----------------------------------------------------------------------------
// Stored JSON snapshots
// -----------------------------------------------------------------------------

/// Parses a stored JSON snapshot into its domain type.
pub(crate) fn decode<T: serde::de::DeserializeOwned>(
    value: Value,
    what: &str,
) -> Result<T, ServiceError> {
    serde_json::from_value(value).map_err(|_| corrupt(what))
}

/// Serialises a domain value into the JSON snapshot that is stored.
pub(crate) fn encode<T: serde::Serialize>(value: &T) -> Result<Value, ServiceError> {
    serde_json::to_value(value).map_err(|error| ServiceError::Database(Box::new(error)))
}

/// Restores a hold from its snapshot and determines its current state
/// from the release flag, conversion flag and expiry time (L16, L17).
pub(crate) fn hold_in_state(
    snapshot: Value,
    expires_at: DateTime<Utc>,
    checked_at: DateTime<Utc>,
    converted: bool,
    released: bool,
) -> Result<Hold, ServiceError> {
    let hold: Hold = decode(snapshot, "hold")?;

    let state = if released {
        HoldState::Released
    } else {
        HoldState::at(converted, expires_at, checked_at)
    };

    Ok(hold.in_state(state))
}

// -----------------------------------------------------------------------------
// Test support
// -----------------------------------------------------------------------------

#[cfg(test)]
pub(crate) use crate::{
    holds::find_hold,
    inventory::{configuration, insert_configuration},
    orders::find_order,
};
#[cfg(test)]
use sqlx::PgPool;

/// Returns seats with an unexpired hold or a claim assigned to an order.
/// A claim with no expiry remains reserved after the original hold expires.
#[cfg(test)]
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

#[cfg(test)]
mod tests;
