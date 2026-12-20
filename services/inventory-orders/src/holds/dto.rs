//! JSON input for seat reservations (L12, L16).

use serde::Deserialize;
use validator::Validate;

/// Reject unknown fields during binding and validate the number
/// of requested seats before applying collection rules (L12, L16).
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RawHoldRequest {
    #[validate(length(min = 1, max = 10))]
    pub(super) seat_ids: Vec<String>,
}
