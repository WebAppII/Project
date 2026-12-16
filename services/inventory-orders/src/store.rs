//! PostgreSQL queries for Inventory & Orders.
//! Operations that participate in a transaction use the caller's transaction.

use crate::domain::{Hold, HoldState};
use crate::service::{ServiceError, corrupt};
#[cfg(test)]
pub(crate) use crate::{
    holds::find_hold,
    inventory::{configuration, insert_configuration},
    orders::find_order,
};
use chrono::{DateTime, Utc};
use serde_json::Value;
#[cfg(test)]
use sqlx::PgPool;

impl From<sqlx::Error> for ServiceError {
    fn from(error: sqlx::Error) -> Self {
        // Classify an acquisition timeout separately from query failures (L17).
        match error {
            sqlx::Error::PoolTimedOut => Self::DatabasePoolTimedOut,
            other => Self::Database(Box::new(other)),
        }
    }
}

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

/// Locks the customer quota first, then the basket seats in stable order (L19).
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

/// The seat identifiers as the text array of the columns.
/// A stored hold in the state given by its conversion flag and its deadline.
pub(crate) fn hold_in_state(
    snapshot: Value,
    expires_at: DateTime<Utc>,
    checked_at: DateTime<Utc>,
    converted: bool,
) -> Result<Hold, ServiceError> {
    let hold: Hold = decode(snapshot, "hold")?;
    Ok(hold.in_state(HoldState::at(converted, expires_at, checked_at)))
}

#[cfg(test)]
mod tests {
    use super::{ServiceError, encode};
    use serde::{Serialize, Serializer};

    #[test]
    fn a_snapshot_serialization_failure_is_a_database_error() {
        struct UnserializableSnapshot;

        impl Serialize for UnserializableSnapshot {
            fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                Err(serde::ser::Error::custom("snapshot cannot be serialized"))
            }
        }

        let outcome = encode(&UnserializableSnapshot);
        let is_expected_error = matches!(
            &outcome,
            Err(ServiceError::Database(error))
                if error.to_string() == "snapshot cannot be serialized"
        );
        assert!(
            is_expected_error,
            "expected a database error, got {outcome:?}"
        );
    }
}
