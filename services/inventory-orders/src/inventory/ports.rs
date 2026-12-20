//! Outbound ports for inventory provisioning and seat availability (L15).

use super::SessionInventory;
use super::service::{SeatPageCursor, SeatPageOutcome};
use crate::domain::SessionId;
use crate::service::ServiceError;

/// Defines the persistence operations required to provision session inventory (L15).
pub(crate) trait InventoryStore {
    /// Returns the stored configuration, or `None` if the session has no inventory.
    async fn configuration(
        &self,
        session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError>;

    /// Inserts the configuration without overwriting an existing one.
    /// Returns `true` if inserted and `false` if the session already exists.
    async fn insert_configuration(
        &self,
        session: &SessionId,
        configuration: &SessionInventory,
    ) -> Result<bool, ServiceError>;
}

/// Reads cursor-paginated seat availability with optional sector filtering (L18).
pub(crate) trait SeatPageReader {
    async fn seat_page(
        &self,
        session: &SessionId,
        sector: Option<&str>,
        cursor: SeatPageCursor,
        limit: usize,
    ) -> Result<SeatPageOutcome, ServiceError>;
}
