//! HTTP handlers for creating, reading and releasing seat holds (L10, L12, L24).

use super::service::{get_visible_hold, place_hold, release_hold};
use super::validation::HoldRequest;
use crate::auth::AuthenticatedCustomer;
use crate::domain::{Hold, HoldId, ReadScope, SessionId};
use crate::error::{self, Problem, Result};
use crate::http::{
    extract::ValidatedJson,
    headers::{conditional_json, idempotency_key, if_match},
};
use crate::state::App;
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use std::sync::Arc;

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
        app.as_ref(),
        &SessionId::new(session).ok_or_else(|| {
            Problem::new(&error::INVALID_PARAMETER, "Session ID must not be empty")
        })?,
        &customer,
        &key,
        request.seat_ids,
    )
    .await?;
    if let Some(redis) = &app.leases {
        redis.flush(&app.db, hold.hold_id.number()).await;
    }
    Ok(hold_response(hold))
}

/// Return the same 404 for missing holds and holds outside the caller's scope (L24).
pub(crate) async fn get_hold(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Extension(scope): Extension<ReadScope>,
    headers: HeaderMap,
) -> Result<Response> {
    let missing = || Problem::new(&error::HOLD_NOT_FOUND, "Hold not found");
    let id = HoldId::parse(&id).ok_or_else(missing)?;
    let hold = get_visible_hold(&app.db, id, &scope)
        .await?
        .ok_or_else(missing)?;

    Ok(conditional_json(&headers, hold.version, hold))
}

/// Handles DELETE /holds/{id} for the authenticated owner (L11, L24).
/// An optional If-Match header protects against stale writes (L19).
/// Expired and previously released holds return 204 when the
/// precondition is satisfied.
pub(crate) async fn release(
    State(app): State<Arc<App>>,
    Extension(AuthenticatedCustomer(customer)): Extension<AuthenticatedCustomer>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let hold =
        HoldId::parse(&id).ok_or_else(|| Problem::new(&error::HOLD_NOT_FOUND, "Hold not found"))?;

    release_hold(&app.db, hold, &customer, |version| {
        if_match(&headers, version)
    })
    .await?;

    if let Some(redis) = &app.leases {
        redis.flush(&app.db, hold.number()).await;
    }
    Ok((StatusCode::NO_CONTENT, [("cache-control", "no-store")]).into_response())
}
