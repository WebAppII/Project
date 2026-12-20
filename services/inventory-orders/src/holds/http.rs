//! HTTP handlers for creating holds and reading them as their owner.

use std::{collections::HashSet, sync::Arc};

use crate::http::extract::{JsonInput, ValidatedJson};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use validator::Validate;

use super::service::{get_customer_hold, place_hold};
use crate::auth::AuthenticatedCustomer;
use crate::domain::{Hold, HoldId, RequestKey, SeatId, SessionId};
use crate::error::{self, Problem, Result};
use crate::service::FieldViolation;
use crate::state::App;

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RawHoldRequest {
    #[validate(length(min = 1, max = 10))]
    seat_ids: Vec<String>,
}

/// Construct domain identifiers after collecting field violations (L16).
pub(crate) struct HoldRequest {
    seat_ids: Vec<SeatId>,
}

/// The ETag of a representation: its version (L11).
pub(crate) fn etag(version: u32) -> String {
    format!("\"{version}\"")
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
            if !seen.insert(value) {
                errors.push(FieldViolation::new(
                    format!("seatIds[{index}]"),
                    "invalid_value",
                    "must not repeat a previous seat ID",
                ));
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

/// Builds the `201 Created` response with a `Location` header (L11).
/// A replay returns the hold as it was created.
fn hold_response(hold: Hold) -> Response {
    (
        StatusCode::CREATED,
        [
            ("location", format!("/holds/{}", hold.hold_id)),
            ("cache-control", "no-store".to_owned()),
        ],
        Json(hold),
    )
        .into_response()
}

/// Parses the `Idempotency-Key` header into a key: a UUID, compared in lower case.
pub(crate) fn idempotency_key(headers: &HeaderMap) -> Result<RequestKey> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .and_then(RequestKey::parse)
        .ok_or(Problem::new(
            &error::INVALID_IDEMPOTENCY_KEY,
            "Idempotency-Key must be a UUID",
        ))
}

/// Handles POST /sessions/{id}/holds and delegates the reservation to the service layer.
pub(crate) async fn hold(
    State(app): State<Arc<App>>,
    Extension(AuthenticatedCustomer(customer)): Extension<AuthenticatedCustomer>,
    Path(session): Path<String>,
    headers: HeaderMap,
    payload: Result<ValidatedJson<HoldRequest>>,
) -> Result<Response> {
    let key = idempotency_key(&headers)?;
    let ValidatedJson(request) = payload?;
    let hold = place_hold(
        &app.db,
        &SessionId::new(session).ok_or_else(|| {
            Problem::new(&error::INVALID_PARAMETER, "Session ID must not be empty")
        })?,
        &customer,
        &key,
        request.seat_ids,
    )
    .await?;
    Ok(hold_response(hold))
}

/// Returns the current state of a hold owned by the authenticated customer.
pub(crate) async fn get_hold(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Extension(AuthenticatedCustomer(owner)): Extension<AuthenticatedCustomer>,
) -> Result<Response> {
    let missing = || Problem::new(&error::HOLD_NOT_FOUND, "Hold not found");
    let id = HoldId::parse(&id).ok_or_else(missing)?;
    let hold = get_customer_hold(&app.db, id, &owner)
        .await?
        .ok_or_else(missing)?;

    Ok((
        [
            ("cache-control", "no-store".to_owned()),
            ("etag", etag(hold.version)),
        ],
        Json(hold),
    )
        .into_response())
}
