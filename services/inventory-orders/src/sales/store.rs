//! PostgreSQL adapter for session sales summaries (L17, L19).

use super::ports::SalesReader;
use super::service::{SalesScope, SalesSummary};
use crate::domain::{Money, SessionId};
use crate::service::{ServiceError, corrupt};

use chrono::{DateTime, Utc};
use sqlx::PgPool;

// -----------------------------------------------------------------------------
// Query result (L17)
// -----------------------------------------------------------------------------

/// Aggregated seat counts and gross sales in integer cents (L30).
struct SalesRow {
    free_seats: i64,
    held_seats: i64,
    sold_seats: i64,
    gross_cents: String,
    as_of: DateTime<Utc>,
}

// -----------------------------------------------------------------------------
// Session sales summary (L17, L19, L24)
// -----------------------------------------------------------------------------

impl SalesReader for PgPool {
    async fn sales_summary(
        &self,
        session: &SessionId,
        scope: &SalesScope,
    ) -> Result<Option<SalesSummary>, ServiceError> {
        let organiser = match scope {
            SalesScope::Organiser(id) => Some(id.as_str()),
            SalesScope::All => None,
        };

        // Read availability and sales from the same database snapshot.
        // Restrict visibility before calculating the summary (L19, L24).
        let row = sqlx::query_as!(
            SalesRow,
            r#"
            WITH visible_session AS (
                SELECT session_id
                FROM inventory
                WHERE session_id = $1
                  AND (
                      $2::text IS NULL
                      OR configuration ->> 'organiserId' = $2
                  )
            ),
            seat_counts AS (
                SELECT
                    s.session_id,
                    COUNT(*) FILTER (
                        WHERE c.hold_id IS NULL
                    ) AS free_seats,
                    COUNT(*) FILTER (
                        WHERE c.hold_id IS NOT NULL
                          AND (o.response ->> 'state')
                              IS DISTINCT FROM 'PAID'
                    ) AS held_seats,
                    COUNT(*) FILTER (
                        WHERE o.response ->> 'state' = 'PAID'
                    ) AS sold_seats
                FROM visible_session v
                JOIN inventory_seats s
                  ON s.session_id = v.session_id
                LEFT JOIN seat_claims c
                  ON c.session_id = s.session_id
                 AND c.seat_id = s.seat_id
                 AND (
                     c.expires_at IS NULL
                     OR c.expires_at > statement_timestamp()
                 )
                LEFT JOIN orders o
                  ON o.hold_id = c.hold_id
                GROUP BY s.session_id
            ),
            paid_orders AS (
                SELECT
                    h.session_id,
                    SUM(
                        replace(
                            o.response -> 'total' ->> 'amount',
                            '.',
                            ''
                        )::numeric
                    ) AS gross_cents
                FROM visible_session v
                JOIN holds h
                  ON h.session_id = v.session_id
                JOIN orders o
                  ON o.hold_id = h.id
                WHERE o.response ->> 'state' = 'PAID'
                GROUP BY h.session_id
            )
            SELECT
                COALESCE(s.free_seats, 0) AS "free_seats!",
                COALESCE(s.held_seats, 0) AS "held_seats!",
                COALESCE(s.sold_seats, 0) AS "sold_seats!",
                COALESCE(p.gross_cents, 0)::text AS "gross_cents!",
                statement_timestamp() AS "as_of!"
            FROM visible_session v
            LEFT JOIN seat_counts s
              ON s.session_id = v.session_id
            LEFT JOIN paid_orders p
              ON p.session_id = v.session_id
            "#,
            session.as_str(),
            organiser,
        )
        .fetch_optional(self)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };

        let cents = row
            .gross_cents
            .parse::<u64>()
            .map_err(|_| corrupt("gross sales"))?;

        Ok(Some(SalesSummary {
            session_id: session.clone(),
            free_seats: row.free_seats,
            held_seats: row.held_seats,
            sold_seats: row.sold_seats,
            gross_sales: Money::eur(cents),
            as_of: row.as_of,
        }))
    }
}
