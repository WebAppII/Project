//! PostgreSQL adapter for provisioning and cursor-paginated availability (L17, L18).
//!
//! SQLx checks static queries against the schema. Dynamic filters use bound
//! parameters and named row mapping (L17).

use super::SessionInventory;
use crate::domain::{Money, SeatId, SessionId};
use crate::inventory::ports::{InventoryStore, SeatPageReader};
use crate::inventory::service::{
    SeatAvailability, SeatAvailabilityItem, SeatPageCursor, SeatPageOutcome,
};
use crate::service::{ServiceError, corrupt};
use crate::store::{decode, encode};
use serde_json::Value;
use sqlx::PgPool;

// -----------------------------------------------------------------------------
// Inventory configuration
// -----------------------------------------------------------------------------

/// Loads the stored configuration for a session, if it exists.
pub(crate) async fn configuration(db: &PgPool, id: &str) -> Result<Option<Value>, sqlx::Error> {
    sqlx::query_scalar!(
        "SELECT configuration FROM inventory WHERE session_id = $1",
        id
    )
    .fetch_optional(db)
    .await
}

/// Keep the original configuration so the service can compare retries (L11).
pub(crate) async fn insert_configuration(
    db: &PgPool,
    id: &str,
    data: &Value,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query!(
        "INSERT INTO inventory (session_id, configuration) VALUES ($1, $2) ON CONFLICT (session_id) DO NOTHING",
        id, data
    ).execute(db).await?;
    Ok(result.rows_affected() == 1)
}

// -----------------------------------------------------------------------------
// PostgreSQL row mapping
// -----------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct SeatRow {
    seat_id: String,
    sector: String,
    row_label: String,
    seat_number: String,
    price_amount: String,
    price_cents: Option<i64>,
    held: bool,
}

/// Older rows still store only the decimal EUR price (L20, L30).
fn decode_price(cents: Option<i64>, amount: &str) -> Result<Money, ServiceError> {
    match cents {
        Some(value) => u64::try_from(value)
            .map(Money::eur)
            .map_err(|_| corrupt("seat price")),
        None => Money::parse(amount, "EUR").ok_or_else(|| corrupt("seat price")),
    }
}

impl SeatRow {
    fn into_item(self) -> Result<SeatAvailabilityItem, ServiceError> {
        Ok(SeatAvailabilityItem {
            seat_id: SeatId::new(self.seat_id).ok_or_else(|| corrupt("seat ID"))?,
            sector: self.sector,
            row: self.row_label,
            number: self.seat_number,
            price: decode_price(self.price_cents, &self.price_amount)?,
            availability: if self.held {
                SeatAvailability::Held
            } else {
                SeatAvailability::Free
            },
        })
    }
}

// -----------------------------------------------------------------------------
// Cursor pagination
// -----------------------------------------------------------------------------

struct CursorAnchor {
    sector: String,
    row_label: String,
    seat_number: String,
}

/// Recover the remaining sort columns from the last seat of the previous page (L18).
async fn load_cursor_anchor(
    db: &PgPool,
    session: &SessionId,
    seat_id: &str,
    sector: Option<&str>,
) -> Result<Option<CursorAnchor>, sqlx::Error> {
    let anchor = sqlx::query_as!(CursorAnchor,
        "SELECT sector, row_label, seat_number FROM inventory_seats WHERE session_id = $1 AND seat_id = $2",
        session.as_str(), seat_id
    ).fetch_optional(db).await?;
    Ok(anchor.filter(|a| sector.is_none_or(|filter| filter == a.sector.as_str())))
}

/// Only an empty legacy page needs a count. An offset at the end is valid (L18).
async fn validate_legacy_offset(
    db: &PgPool,
    session: &SessionId,
    sector: Option<&str>,
    offset: i64,
) -> Result<bool, sqlx::Error> {
    let mut count = sqlx::QueryBuilder::<sqlx::Postgres>::new(
        "SELECT count(*) FROM inventory_seats WHERE session_id = ",
    );
    count.push_bind(session.as_str());
    if let Some(sector) = sector {
        count.push(" AND sector = ").push_bind(sector);
    }
    let total = count.build_query_scalar::<i64>().fetch_one(db).await?;
    Ok(offset <= total)
}

// -----------------------------------------------------------------------------
// Persistence adapters
// -----------------------------------------------------------------------------

impl InventoryStore for PgPool {
    async fn configuration(
        &self,
        session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError> {
        configuration(self, session.as_str())
            .await?
            .map(|stored| decode(stored, "session configuration"))
            .transpose()
    }

    async fn insert_configuration(
        &self,
        session: &SessionId,
        configuration: &SessionInventory,
    ) -> Result<bool, ServiceError> {
        Ok(insert_configuration(self, session.as_str(), &encode(configuration)?).await?)
    }
}

impl SeatPageReader for PgPool {
    async fn seat_page(
        &self,
        session: &SessionId,
        sector: Option<&str>,
        cursor: SeatPageCursor,
        limit: usize,
    ) -> Result<SeatPageOutcome, ServiceError> {
        let session_id = session.as_str();
        let version = sqlx::query_scalar!(
            "SELECT configuration_version FROM inventory WHERE session_id = $1",
            session_id
        )
        .fetch_optional(self)
        .await?;

        let Some(configuration_version) = version else {
            return Ok(SeatPageOutcome::InventoryNotFound);
        };

        let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(
            "WITH page AS MATERIALIZED (
                SELECT session_id, seat_id, sector, row_label, seat_number, price_amount, price_cents
                FROM inventory_seats WHERE session_id = ",
        );
        query.push_bind(session_id);
        if let Some(sector) = sector {
            query.push(" AND sector = ").push_bind(sector);
        }

        let mut legacy_offset = None;
        match cursor {
            SeatPageCursor::First => {}
            SeatPageCursor::AfterSeat(seat_id) => {
                let Some(anchor) = load_cursor_anchor(self, session, &seat_id, sector).await?
                else {
                    return Ok(SeatPageOutcome::InvalidCursor);
                };

                // Seek past the previous page's final seat (L18).
                query
                    .push(" AND (sector, row_label, seat_number, seat_id) > (")
                    .push_bind(anchor.sector)
                    .push(", ")
                    .push_bind(anchor.row_label)
                    .push(", ")
                    .push_bind(anchor.seat_number)
                    .push(", ")
                    .push_bind(seat_id)
                    .push(")");
            }
            SeatPageCursor::LegacyOffset(offset) => {
                let Ok(offset) = i64::try_from(offset) else {
                    return Ok(SeatPageOutcome::InvalidCursor);
                };
                legacy_offset = Some(offset);
            }
            SeatPageCursor::Invalid => return Ok(SeatPageOutcome::InvalidCursor),
        }

        query
            .push(" ORDER BY sector, row_label, seat_number, seat_id LIMIT ")
            .push_bind((limit + 1) as i64);
        if let Some(offset) = legacy_offset {
            query.push(" OFFSET ").push_bind(offset);
        }
        query.push(
            ")
            SELECT p.seat_id, p.sector, p.row_label, p.seat_number, p.price_amount, p.price_cents,
                   c.seat_id IS NOT NULL AS held
            FROM page p
            LEFT JOIN seat_claims c ON c.session_id = p.session_id AND c.seat_id = p.seat_id
                AND (c.expires_at IS NULL OR c.expires_at > now())
            ORDER BY p.sector, p.row_label, p.seat_number, p.seat_id",
        );

        let mut rows = query.build_query_as::<SeatRow>().fetch_all(self).await?;

        if let Some(offset) = legacy_offset.filter(|offset| *offset > 0 && rows.is_empty())
            && !validate_legacy_offset(self, session, sector, offset).await?
        {
            return Ok(SeatPageOutcome::InvalidCursor);
        }

        // Fetch one extra row to detect a next page without counting all seats (L18).
        let next_seat_id = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.seat_id.clone())
        } else {
            None
        };

        let items = rows
            .into_iter()
            .map(SeatRow::into_item)
            .collect::<Result<Vec<_>, ServiceError>>()?;

        Ok(SeatPageOutcome::Found {
            configuration_version,
            items,
            next_seat_id,
        })
    }
}
