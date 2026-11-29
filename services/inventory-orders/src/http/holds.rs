//! HTTP handlers for creating holds and reading them as their owner.

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

use crate::domain::{CustomerId, Hold, HoldId, RequestKey, SeatId, SessionId};
use crate::error::{self, Problem, Result};
use crate::service::get_customer_hold;
use crate::{App, body, version};

/// Authenticates the customer and returns the token subject used for ownership checks.
pub(crate) async fn customer_id(app: &App, headers: &HeaderMap) -> Result<CustomerId> {
    app.verifier
        .authenticate_customer(headers)
        .await
        .map(CustomerId::new)
        .map_err(Problem::from)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HoldRequest {
    seat_ids: Vec<SeatId>,
}

/// The ETag of a representation: its version (L11).
pub(crate) fn etag(version: u32) -> String {
    format!("\"{version}\"")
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
    State(app): State<App>,
    Path(session): Path<String>,
    headers: HeaderMap,
    payload: std::result::Result<Json<HoldRequest>, JsonRejection>,
) -> Result<Response> {
    version(&headers)?;
    let customer = customer_id(&app, &headers).await?;
    let key = idempotency_key(&headers)?;
    let requested = body(payload)?.seat_ids;
    let hold = crate::service::place_hold(
        &app.db,
        &SessionId::new(session),
        &customer,
        &key,
        requested,
    )
    .await?;
    Ok(hold_response(hold))
}

/// Returns the current state of a hold owned by the authenticated customer.
pub(crate) async fn get_hold(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    version(&headers)?;
    let owner = customer_id(&app, &headers).await?;
    let missing = || Problem::new(&error::HOLD_NOT_FOUND, "Hold not found");
    let id = HoldId::parse(&id).ok_or_else(missing)?;
    let hold = get_customer_hold(&app.db, id, &owner)
        .await?
        .ok_or_else(missing)?;

    // The state and its version come from the lifecycle of the hold (domain::HoldState)
    Ok((
        [
            ("cache-control", "no-store".to_owned()),
            ("etag", etag(hold.version)),
        ],
        Json(hold),
    )
        .into_response())
}
