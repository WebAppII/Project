//! Use case for reading session sales summaries (L06, L15).

use super::ports::SalesReader;
use crate::domain::{Money, SessionId};
use crate::service::ServiceError;
use chrono::{DateTime, Utc};
use serde::Serialize;

// -----------------------------------------------------------------------------
// Authorisation scope (L24)
// -----------------------------------------------------------------------------

/// Organisers can read their own sessions. Administrators can read all sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SalesScope {
    Organiser(String),
    All,
}

// -----------------------------------------------------------------------------
// Sales summary (L15, L30)
// -----------------------------------------------------------------------------

/// Seat counts and gross sales calculated at the same instant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SalesSummary {
    pub session_id: SessionId,
    pub free_seats: i64,
    pub held_seats: i64,
    pub sold_seats: i64,
    pub gross_sales: Money,
    pub as_of: DateTime<Utc>,
}

// -----------------------------------------------------------------------------
// Session sales summary use case (L15)
// -----------------------------------------------------------------------------

/// Returns the sales summary when the session is visible to the caller.
pub(crate) async fn get_sales_summary(
    sales: &impl SalesReader,
    session: &SessionId,
    scope: &SalesScope,
) -> Result<Option<SalesSummary>, ServiceError> {
    sales.sales_summary(session, scope).await
}
