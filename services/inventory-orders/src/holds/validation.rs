//! Collect seat selection errors before passing identifiers to the service (L16).

use super::dto::RawHoldRequest;
use crate::domain::SeatId;
use crate::http::extract::JsonInput;
use crate::service::FieldViolation;
use std::collections::HashSet;
use validator::Validate;

/// A validated selection of distinct seat identifiers (L16).
pub(crate) struct HoldRequest {
    pub(super) seat_ids: Vec<SeatId>,
}

impl JsonInput for HoldRequest {
    type Raw = RawHoldRequest;
    const DETAIL: &'static str = "Supply 1 to 10 distinct seats";
}

impl TryFrom<RawHoldRequest> for HoldRequest {
    type Error = Vec<FieldViolation>;

    fn try_from(body: RawHoldRequest) -> std::result::Result<Self, Self::Error> {
        let mut errors = Vec::new();

        if body.validate().is_err() {
            errors.push(FieldViolation::new(
                "seatIds",
                "invalid_value",
                "must contain 1 to 10 seat IDs",
            ));
        }

        // Collect individual seat violations even when the collection
        // size is invalid, so the client receives all errors together (L16).
        let mut seen = HashSet::new();
        let mut seat_ids = Vec::new();

        for (index, value) in body.seat_ids.iter().enumerate() {
            let Some(id) = SeatId::new(value.as_str()) else {
                errors.push(FieldViolation::new(
                    format!("seatIds[{index}]"),
                    "invalid_value",
                    "must not be empty",
                ));
                continue;
            };

            // Report duplicates at their original position in the request (L16).
            if !seen.insert(value) {
                errors.push(FieldViolation::new(
                    format!("seatIds[{index}]"),
                    "invalid_value",
                    "must not repeat a previous seat ID",
                ));
                continue;
            }

            seat_ids.push(id);
        }

        if errors.is_empty() {
            Ok(Self { seat_ids })
        } else {
            Err(errors)
        }
    }
}
