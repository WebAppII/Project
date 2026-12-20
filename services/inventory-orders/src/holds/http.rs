//! Create holds for customers and read holds within the caller's scope (L10, L24).

use super::service::{get_visible_hold, place_hold};
use super::validation::HoldRequest;
use crate::auth::AuthenticatedCustomer;
use crate::domain::{Hold, HoldId, HoldReadScope, SessionId};
use crate::error::{self, Problem, Result};
use crate::http::{
    extract::ValidatedJson,
    headers::{etag, idempotency_key},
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

/// Return the same 404 for missing holds and holds outside the caller's scope (L24).
pub(crate) async fn get_hold(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Extension(scope): Extension<HoldReadScope>,
) -> Result<Response> {
    let missing = || Problem::new(&error::HOLD_NOT_FOUND, "Hold not found");
    let id = HoldId::parse(&id).ok_or_else(missing)?;
    let hold = get_visible_hold(&app.db, id, &scope)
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
