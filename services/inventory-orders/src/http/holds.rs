//! HTTP handlers for creating holds and reading them as their owner.

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{self, Problem, Result};
use crate::service::{HoldState, get_customer_hold};
use crate::{App, body, version};

/// Authenticates the customer and returns the token subject used for ownership checks.
pub(crate) async fn customer_id(app: &App, headers: &HeaderMap) -> Result<String> {
    app.verifier
        .authenticate_customer(headers)
        .await
        .map_err(Problem::from)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HoldRequest {
    seat_ids: Vec<String>,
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
    State(app): State<App>,
    Path(session): Path<String>,
    headers: HeaderMap,
    payload: std::result::Result<Json<HoldRequest>, JsonRejection>,
) -> Result<Response> {
    version(&headers)?;
    let customer = customer_id(&app, &headers).await?;
    let key = idempotency_key(&headers)?;
    let requested = body(payload)?.seat_ids;
    let response = crate::service::place_hold(&app.db, session, customer, key, requested).await?;
    hold_response(response)
}

/// Returns the current state of a hold owned by the authenticated customer.
pub(crate) async fn get_hold(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    version(&headers)?;
    let owner = customer_id(&app, &headers).await?;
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
