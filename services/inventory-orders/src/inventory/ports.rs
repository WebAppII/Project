//! Persistence ports for inventory provisioning and seat availability (L06, L15).

use super::service::{SeatPageCursor, SeatPageOutcome, SessionInventory};
use crate::domain::SessionId;
use crate::service::ServiceError;

/// Provides the inventory data needed by provisioning and seat availability (L15).
pub(crate) trait InventoryStore {
    async fn configuration(
        &self,
        session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError>;

    async fn insert_configuration(
        &self,
        session: &SessionId,
        configuration: &SessionInventory,
    ) -> Result<bool, ServiceError>;
}

/// Reads a cursor-paginated page of the seat map (L18).
pub(crate) trait SeatPageReader {
    async fn seat_page(
        &self,
        session_id: &str,
        sector: Option<&str>,
        cursor: SeatPageCursor,
        limit: usize,
    ) -> Result<SeatPageOutcome, ServiceError>;
}
