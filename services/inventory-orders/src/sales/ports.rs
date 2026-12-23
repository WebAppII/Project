//! Persistence port for session sales summaries (L06, L15).

use super::service::{SalesScope, SalesSummary};
use crate::domain::SessionId;
use crate::service::ServiceError;

/// Reads a sales summary within the caller's authorisation scope (L24).
///
/// A missing session and a session belonging to another organiser
/// both return None to avoid disclosing its existence.
pub(crate) trait SalesReader {
    async fn sales_summary(
        &self,
        session: &SessionId,
        scope: &SalesScope,
    ) -> Result<Option<SalesSummary>, ServiceError>;
}
