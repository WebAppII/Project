//! PostgreSQL adapter for inventory (L17, L19).
use crate::domain::{Money, SeatId, SessionId};
use crate::inventory::ports::{InventoryStore, SeatPageReader};
use crate::inventory::service::{
    SeatAvailability, SeatAvailabilityItem, SeatPageCursor, SeatPageOutcome, SessionInventory,
};
use crate::service::{ServiceError, corrupt};
use crate::store::{decode, encode};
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

impl SeatPageReader for PgPool {
    async fn seat_page(
        &self,
        session_id: &str,
        sector: Option<&str>,
        cursor: SeatPageCursor,
        limit: usize,
    ) -> Result<SeatPageOutcome, ServiceError> {
        let version = sqlx::query_scalar::<_, i64>(
            "SELECT configuration_version FROM inventory WHERE session_id = $1",
        )
        .bind(session_id)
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
                let anchor = sqlx::query_as::<_, (String, String, String)>(
                    "SELECT sector, row_label, seat_number FROM inventory_seats
                     WHERE session_id = $1 AND seat_id = $2",
                )
                .bind(session_id)
                .bind(&seat_id)
                .fetch_optional(self)
                .await?;

                let Some((anchor_sector, row, number)) = anchor else {
                    return Ok(SeatPageOutcome::InvalidCursor);
                };
                if sector.is_some_and(|filter| filter != anchor_sector.as_str()) {
                    return Ok(SeatPageOutcome::InvalidCursor);
                }

                // Seek past the previous page's final seat (L18).
                query
                    .push(" AND (sector, row_label, seat_number, seat_id) > (")
                    .push_bind(anchor_sector)
                    .push(", ")
                    .push_bind(row)
                    .push(", ")
                    .push_bind(number)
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
                   c.seat_id IS NOT NULL
            FROM page p
            LEFT JOIN seat_claims c ON c.session_id = p.session_id AND c.seat_id = p.seat_id
                AND (c.expires_at IS NULL OR c.expires_at > now())
            ORDER BY p.sector, p.row_label, p.seat_number, p.seat_id",
        );

        let mut rows = query
            .build_query_as::<(String, String, String, String, String, Option<i64>, bool)>()
            .fetch_all(self)
            .await?;

        // Older cursors allowed an offset exactly at the end of the list.
        if let Some(offset) = legacy_offset.filter(|offset| *offset > 0 && rows.is_empty()) {
            let mut count = sqlx::QueryBuilder::<sqlx::Postgres>::new(
                "SELECT count(*) FROM inventory_seats WHERE session_id = ",
            );
            count.push_bind(session_id);
            if let Some(sector) = sector {
                count.push(" AND sector = ").push_bind(sector);
            }
            let total = count.build_query_scalar::<i64>().fetch_one(self).await?;
            if offset > total {
                return Ok(SeatPageOutcome::InvalidCursor);
            }
        }

        let next_seat_id = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.0.clone())
        } else {
            None
        };

        let items = rows
            .into_iter()
            .map(
                |(seat_id, sector, row, number, price_amount, price_cents, held)| {
                    // Rows written before the expansion still have their decimal price (L20).
                    let price = match price_cents {
                        Some(cents) => {
                            Money::eur(u64::try_from(cents).map_err(|_| corrupt("seat price"))?)
                        }
                        None => Money::parse(&price_amount, "EUR")
                            .ok_or_else(|| corrupt("seat price"))?,
                    };
                    Ok(SeatAvailabilityItem {
                        seat_id: SeatId::new(seat_id).ok_or_else(|| corrupt("seat ID"))?,
                        sector,
                        row,
                        number,
                        price,
                        availability: if held {
                            SeatAvailability::Held
                        } else {
                            SeatAvailability::Free
                        },
                    })
                },
            )
            .collect::<Result<Vec<_>, ServiceError>>()?;

        Ok(SeatPageOutcome::Found {
            configuration_version,
            items,
            next_seat_id,
        })
    }
}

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
