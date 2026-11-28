//! HTTP handlers for creating holds and reading them as their owner.

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{App, Problem, Result, auth::AuthError, body, version};

/// Authenticates the customer and returns the token subject used for ownership checks.
pub(crate) async fn customer_id(app: &App, headers: &HeaderMap) -> Result<String> {
    app.verifier
        .authenticate_customer(headers)
        .await
        .map_err(|error| match error {
            AuthError::Unauthorized => {
                Problem(StatusCode::UNAUTHORIZED, "Invalid or missing bearer token")
            }
            AuthError::Forbidden => Problem(StatusCode::FORBIDDEN, "Missing customer role"),
            AuthError::Unavailable => Problem(
                StatusCode::SERVICE_UNAVAILABLE,
                "Identity provider unavailable",
            ),
        })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HoldRequest {
    seat_ids: Vec<String>,
}

/// Builds the 201 Created response with the hold JSON and a Location header for retrieving it.
fn hold_response(response: Value) -> Response {
    (
        StatusCode::CREATED,
        [
            (
                "location",
                format!("/holds/{}", response["holdId"].as_str().unwrap()),
            ),
            ("cache-control", "no-store".to_string()),
        ],
        Json(response),
    )
        .into_response()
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
        .ok_or(Problem(
            StatusCode::BAD_REQUEST,
            "Valid Idempotency-Key required",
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
    Ok(hold_response(response))
}

/// Returns the current state of a hold owned by the authenticated customer.
pub(crate) async fn get_hold(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    version(&headers)?;
    let owner = customer_id(&app, &headers).await?;
    let missing = Problem(StatusCode::NOT_FOUND, "Hold not found");
    let id = id
        .strip_prefix("hold_")
        .and_then(|id| id.parse::<i64>().ok())
        .ok_or(missing)?;
    let (mut response, expired, converted) = crate::store::find_hold(&app.db, id, &owner)
        .await?
        .ok_or(Problem(StatusCode::NOT_FOUND, "Hold not found"))?;

    // The stored response is the original creation snapshot.
    // Reflect expiry or conversion in the current state and ETag.
    let etag = if expired || converted {
        response["state"] = json!(if converted { "CONVERTED" } else { "EXPIRED" });
        response["version"] = json!(2);
        "\"2\""
    } else {
        "\"1\""
    };
    Ok((
        [("cache-control", "no-store"), ("etag", etag)],
        Json(response),
    )
        .into_response())
}
