//! HTTP handlers for creating holds and reading them as their owner.

use std::{collections::HashSet, sync::Arc};

use axum::{
    Extension, Json,
    extract::{FromRequest, Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use super::service::{get_customer_hold, place_hold};
use crate::auth::AuthenticatedCustomer;
use crate::domain::{CustomerId, Hold, HoldId, RequestKey, SeatId, SessionId};
use crate::error::{self, Problem, Result};
use crate::service::FieldViolation;
use crate::state::App;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HoldRequest {
    seat_ids: Vec<SeatId>,
}

/// The ETag of a representation: its version (L11).
pub(crate) fn etag(version: u32) -> String {
    format!("\"{version}\"")
}

/// Parses JSON and reports all hold DTO violations in one response (L16).
pub(crate) struct ValidatedJson<T>(T);

impl<S: Send + Sync> FromRequest<S> for ValidatedJson<HoldRequest> {
    type Rejection = Problem;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let Json(body) = Json::<HoldRequest>::from_request(request, state)
            .await
            .map_err(Problem::from)?;

        let mut errors = Vec::new();
        if !(1..=10).contains(&body.seat_ids.len()) {
            errors.push(FieldViolation::new(
                "seatIds",
                "invalid_value",
                "must contain 1 to 10 seat IDs",
            ));
        }

        let mut seen = HashSet::new();
        for (index, value) in body.seat_ids.iter().enumerate() {
            if value.as_str().is_empty() {
                errors.push(FieldViolation::new(
                    format!("seatIds[{index}]"),
                    "invalid_value",
                    "must not be empty",
                ));
            } else if !seen.insert(value) {
                errors.push(FieldViolation::new(
                    format!("seatIds[{index}]"),
                    "invalid_value",
                    "must not repeat a previous seat ID",
                ));
            }
        }

        if errors.is_empty() {
            Ok(Self(body))
        } else {
            Err(
                Problem::new(&error::VALIDATION_FAILED, "Supply 1 to 10 distinct seats")
                    .with_errors(errors),
            )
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
        &SessionId::new(session),
        &CustomerId::new(customer),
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
    let hold = get_customer_hold(&app.db, id, &CustomerId::new(owner))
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
