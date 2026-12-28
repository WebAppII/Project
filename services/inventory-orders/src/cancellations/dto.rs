//! JSON input for full order cancellation requests (L12, L16).

use serde::Deserialize;
use validator::Validate;

/// Reject unknown fields and require a non-empty cancellation reason.
#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RawCancellationRequest {
    #[validate(length(min = 1))]
    pub(super) reason: String,
}
