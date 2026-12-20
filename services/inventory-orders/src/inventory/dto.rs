//! Session inventory received from Catalogue and stored as a snapshot (L12).

use crate::domain::Money;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use validator::Validate;

/// Reject unknown fields during binding, before validating field values (L12, L16).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SessionInventory {
    #[validate(range(min = 1))]
    pub configuration_version: i64,
    #[validate(length(min = 1))]
    pub event_id: String,
    #[validate(length(min = 1))]
    pub organiser_id: String,
    #[validate(length(min = 1))]
    pub venue_id: String,
    #[validate(length(min = 1))]
    pub plan_id: String,
    pub sales_open_at: DateTime<Utc>,
    pub sales_close_at: DateTime<Utc>,
    pub starts_at: DateTime<Utc>,
    #[validate(length(min = 1))]
    #[validate(nested)]
    pub seats: Vec<InventorySeat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct InventorySeat {
    // Keep raw input until all provisioning violations can be reported together (L16).
    #[validate(length(min = 1))]
    pub seat_id: String,
    #[validate(length(min = 1))]
    pub sector: String,
    #[validate(length(min = 1))]
    pub row: String,
    #[validate(length(min = 1))]
    pub number: String,
    #[validate(length(min = 1))]
    pub price_tier_id: String,
    pub unit_price: InventoryPrice,
}

/// Keep raw values until all provisioning violations have been collected (L16).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InventoryPrice {
    amount: String,
    pub(super) currency: String,
}

impl InventoryPrice {
    /// Check the decimal value independently of the submitted currency (L16).
    pub(super) fn valid_amount(&self) -> bool {
        Money::parse(&self.amount, "EUR").is_some_and(|m| m.cents() <= u64::MAX / 10)
    }

    /// Bound the unit price so ten seats fit in a u64 total (L30).
    pub(crate) fn to_money(&self) -> Option<Money> {
        Money::parse(&self.amount, &self.currency).filter(|m| m.cents() <= u64::MAX / 10)
    }
}
