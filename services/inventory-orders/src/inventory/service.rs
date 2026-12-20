//! Use cases for provisioning inventory and reading seat availability (L06, L15).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use super::ports::{InventoryStore, SeatPageReader};
use crate::domain::{Money, SeatId, SessionId};
use crate::service::{FieldViolation, ServiceError};

/// The frozen seat configuration of a session, as Catalogue sends it and as it is stored (L12: the body is
/// bound strictly to this type, so an unknown field or a value of the wrong type is a 400 before any rule runs).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SessionInventory {
    pub configuration_version: i64,
    pub event_id: String,
    pub organiser_id: String,
    pub venue_id: String,
    pub plan_id: String,
    pub sales_open_at: DateTime<Utc>,
    pub sales_close_at: DateTime<Utc>,
    pub starts_at: DateTime<Utc>,
    pub seats: Vec<InventorySeat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct InventorySeat {
    // Keep raw input until all provisioning violations can be reported together (L16).
    pub seat_id: String,
    pub sector: String,
    pub row: String,
    pub number: String,
    pub price_tier_id: String,
    pub unit_price: InventoryPrice,
}

/// Keep raw values until all provisioning violations have been collected (L16).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InventoryPrice {
    amount: String,
    currency: String,
}

impl InventoryPrice {
    /// A basket contains at most ten seats. Preserve the existing per-seat limit.
    pub(crate) fn to_money(&self) -> Option<Money> {
        Money::parse(&self.amount, &self.currency).filter(|m| m.cents() <= u64::MAX / 10)
    }
}

/// Checks the session dates, seat IDs, and EUR prices, then returns the configuration version.
/// Every broken rule is collected, so the caller learns all of them in one answer (L16).
pub(crate) fn validate_configuration(
    config: &SessionInventory,
) -> Result<i64, Vec<FieldViolation>> {
    let mut violations = Vec::new();
    let mut required = |field: String, value: &str| {
        if value.is_empty() {
            violations.push(FieldViolation::new(field, "required", "must not be empty"));
        }
    };

    required("eventId".into(), &config.event_id);
    required("organiserId".into(), &config.organiser_id);
    required("venueId".into(), &config.venue_id);
    required("planId".into(), &config.plan_id);
    for (index, seat) in config.seats.iter().enumerate() {
        let path = |field: &str| format!("seats[{index}].{field}");
        required(path("seatId"), seat.seat_id.as_str());
        required(path("sector"), &seat.sector);
        required(path("row"), &seat.row);
        required(path("number"), &seat.number);
        required(path("priceTierId"), &seat.price_tier_id);
    }

    if config.configuration_version < 1 {
        violations.push(FieldViolation::new(
            "configurationVersion",
            "invalid_value",
            "must be at least 1",
        ));
    }
    if config.sales_open_at >= config.sales_close_at {
        violations.push(FieldViolation::new(
            "salesOpenAt",
            "invalid_range",
            "must be earlier than salesCloseAt",
        ));
    }
    if config.sales_close_at > config.starts_at {
        violations.push(FieldViolation::new(
            "salesCloseAt",
            "invalid_range",
            "must not be later than startsAt",
        ));
    }
    if config.seats.is_empty() {
        violations.push(FieldViolation::new(
            "seats",
            "invalid_size",
            "must contain at least one seat",
        ));
    }

    let mut unique = HashSet::new();
    for (index, seat) in config.seats.iter().enumerate() {
        if !seat.seat_id.is_empty() && !unique.insert(seat.seat_id.as_str()) {
            violations.push(FieldViolation::new(
                format!("seats[{index}].seatId"),
                "duplicate",
                format!("seat '{}' appears more than once", seat.seat_id),
            ));
        }
        if seat.unit_price.currency != "EUR" {
            violations.push(FieldViolation::new(
                format!("seats[{index}].unitPrice.currency"),
                "invalid_value",
                "must be EUR",
            ));
        } else if seat.unit_price.to_money().is_none() {
            violations.push(FieldViolation::new(
                format!("seats[{index}].unitPrice.amount"),
                "invalid_format",
                "must be a decimal amount with two fractional digits",
            ));
        }
    }

    if violations.is_empty() {
        Ok(config.configuration_version)
    } else {
        violations.sort_by(|a, b| a.field.cmp(&b.field));
        Err(violations)
    }
}

pub(crate) enum ProvisioningOutcome {
    Created(i64),
    Unchanged(i64),
    Conflict,
    InvalidConfiguration(Vec<FieldViolation>),
}

/// Decides the outcome of provisioning or retrying a session inventory (L15).
pub(crate) async fn provision_inventory(
    inventory: &impl InventoryStore,
    session: &SessionId,
    configuration: &SessionInventory,
) -> Result<ProvisioningOutcome, ServiceError> {
    let version = match validate_configuration(configuration) {
        Ok(version) => version,
        Err(violations) => return Ok(ProvisioningOutcome::InvalidConfiguration(violations)),
    };

    if inventory
        .insert_configuration(session, configuration)
        .await?
    {
        return Ok(ProvisioningOutcome::Created(version));
    }

    // Compared as values: an identical retry is equal whatever the offsets of its instants
    match inventory.configuration(session).await? {
        Some(existing) if &existing == configuration => Ok(ProvisioningOutcome::Unchanged(version)),
        Some(_) => Ok(ProvisioningOutcome::Conflict),
        None => Err(ServiceError::InventoryNotFound),
    }
}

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
    session_id: &str,
    sector: Option<&str>,
    cursor: SeatPageCursor,
    limit: usize,
) -> Result<SeatPageOutcome, ServiceError> {
    inventory.seat_page(session_id, sector, cursor, limit).await
}
