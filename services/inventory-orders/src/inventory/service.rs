//! Inventory provisioning and seat availability use cases (L15).

use super::ports::{InventoryStore, SeatPageReader};
use super::validation::ValidatedInventory;
use crate::domain::{Money, SeatId, SessionId};
use crate::service::ServiceError;

// -----------------------------------------------------------------------------
// Session provisioning
// -----------------------------------------------------------------------------

pub(crate) enum ProvisioningOutcome {
    Created(i64),
    Unchanged(i64),
    Conflict,
}

/// Decides the outcome of provisioning or retrying a session inventory (L15).
pub(crate) async fn provision_inventory(
    inventory: &impl InventoryStore,
    session: &SessionId,
    input: &ValidatedInventory,
) -> Result<ProvisioningOutcome, ServiceError> {
    let configuration = input.configuration();
    let version = configuration.configuration_version;

    if inventory
        .insert_configuration(session, configuration)
        .await?
    {
        return Ok(ProvisioningOutcome::Created(version));
    }

    // Compare parsed values so equivalent UTC instants match on retry (L11).
    match inventory.configuration(session).await? {
        Some(existing) if &existing == configuration => Ok(ProvisioningOutcome::Unchanged(version)),
        Some(_) => Ok(ProvisioningOutcome::Conflict),
        None => Err(ServiceError::InventoryNotFound),
    }
}

// -----------------------------------------------------------------------------
// Seat availability and pagination (L18)
// -----------------------------------------------------------------------------

pub(crate) enum SeatAvailability {
    Free,
    Held,
}

pub(crate) struct SeatAvailabilityItem {
    pub seat_id: SeatId,
    pub sector: String,
    pub row: String,
    pub number: String,
    pub price: Money,
    pub availability: SeatAvailability,
}

/// Identifies where to resume a seat-map page (L11).
pub(crate) enum SeatPageCursor {
    First,
    AfterSeat(String),
    LegacyOffset(usize),
    Invalid,
}

pub(crate) enum SeatPageOutcome {
    Found {
        configuration_version: i64,
        items: Vec<SeatAvailabilityItem>,
        next_seat_id: Option<String>,
    },
    InventoryNotFound,
    InvalidCursor,
}

/// Reads a page of seats with their current availability (L18).
pub(crate) async fn get_seat_page(
    inventory: &impl SeatPageReader,
    session: &SessionId,
    sector: Option<&str>,
    cursor: SeatPageCursor,
    limit: usize,
) -> Result<SeatPageOutcome, ServiceError> {
    inventory.seat_page(session, sector, cursor, limit).await
}
