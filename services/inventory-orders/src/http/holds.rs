//! HTTP handlers for creating holds and reading them as their owner.

use std::{collections::HashSet, sync::Arc};

use axum::{
    Extension, Json,
    extract::{FromRequest, Path, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::App;
use crate::auth::AuthenticatedCustomer;
use crate::error::{self, Problem, Result};
use crate::service::{FieldViolation, HoldState, SeatId, get_customer_hold};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HoldRequest {
    seat_ids: Vec<String>,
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
            match SeatId::parse(value) {
                None => errors.push(FieldViolation::new(
                    format!("seatIds[{index}]"),
                    "invalid_value",
                    "must not be empty",
                )),
                Some(id) if !seen.insert(id.as_str()) => errors.push(FieldViolation::new(
                    format!("seatIds[{index}]"),
                    "invalid_value",
                    "must not repeat a previous seat ID",
                )),
                Some(_) => {}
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
/// A replay uses the original response body returned by the service.
fn hold_response(response: Value) -> Result<Response> {
    let hold_id = response["holdId"]
        .as_str()
        .ok_or(Problem::new(
            &error::INTERNAL_ERROR,
            "An unexpected internal error occurred",
        ))?
        .to_owned();
    Ok((
        StatusCode::CREATED,
        [
            ("location", format!("/holds/{hold_id}")),
            ("cache-control", "no-store".to_string()),
        ],
        Json(response),
    )
        .into_response())
}

/// Validates the UUID format and normalizes the key so letter case does not affect retries.
pub(crate) fn idempotency_key(headers: &HeaderMap) -> Result<String> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .filter(|value| {
            value.len() == 36
                && value.bytes().enumerate().all(|(index, byte)| {
                    if [8, 13, 18, 23].contains(&index) {
                        byte == b'-'
                    } else {
                        byte.is_ascii_hexdigit()
                    }
                })
        })
        .ok_or(Problem::new(
            &error::INVALID_IDEMPOTENCY_KEY,
            "Idempotency-Key must be a UUID",
        ))
        .map(str::to_ascii_lowercase)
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
    let requested = request.seat_ids;
    let response = crate::service::place_hold(&app.db, session, customer, key, requested).await?;
    hold_response(response)
}

/// Returns the current state of a hold owned by the authenticated customer.
pub(crate) async fn get_hold(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Extension(AuthenticatedCustomer(owner)): Extension<AuthenticatedCustomer>,
) -> Result<Response> {
    let missing = Problem::new(&error::HOLD_NOT_FOUND, "Hold not found");
    let id = id
        .strip_prefix("hold_")
        .and_then(|id| id.parse::<i64>().ok())
        .ok_or_else(|| missing.clone())?;
    let (mut response, state) = get_customer_hold(&app.db, id, &owner)
        .await?
        .ok_or(missing)?;

    // Render the current state and use its version as the ETag (L11).
    let (state_label, version, etag) = match state {
        HoldState::Active => ("ACTIVE", 1, "\"1\""),
        HoldState::Expired => ("EXPIRED", 2, "\"2\""),
        HoldState::Converted => ("CONVERTED", 2, "\"2\""),
    };
    response["state"] = json!(state_label);
    response["version"] = json!(version);
    Ok((
        [("cache-control", "no-store"), ("etag", etag)],
        Json(response),
    )
        .into_response())
}
