//! Validate cancellation requests before invoking the service (L16).

use super::dto::RawCancellationRequest;
use crate::http::extract::JsonInput;
use crate::service::FieldViolation;
use validator::Validate;

/// A cancellation request whose reason satisfies the API contract.
#[derive(Debug)]
pub(crate) struct CancellationRequest {
    pub(super) reason: String,
}

impl JsonInput for CancellationRequest {
    type Raw = RawCancellationRequest;

    const DETAIL: &'static str = "Supply a cancellation reason";
}

impl TryFrom<RawCancellationRequest> for CancellationRequest {
    type Error = Vec<FieldViolation>;

    fn try_from(body: RawCancellationRequest) -> Result<Self, Self::Error> {
        if body.validate().is_err() {
            return Err(vec![FieldViolation::new(
                "reason",
                "required",
                "must not be empty",
            )]);
        }

        Ok(Self {
            reason: body.reason,
        })
    }
}
