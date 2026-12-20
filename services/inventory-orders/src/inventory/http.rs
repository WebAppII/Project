//! HTTP handlers for session inventory provisioning and seat availability.

use axum::{
    Json,
    extract::{FromRequestParts, Path, Query, State},
    http::{HeaderMap, StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::json;

use super::SessionInventory;
use super::service::{
    ProvisioningOutcome, SeatAvailability, SeatPageCursor, SeatPageOutcome, get_seat_page,
    provision_inventory,
};
use super::validation::ValidatedInventory;
use crate::domain::SessionId;
use crate::error::{self, Problem, Result};
use crate::http::{
    extract::{JsonInput, ValidatedJson},
    headers::version,
};
use crate::service::FieldViolation;
use crate::state::App;

use std::sync::Arc;

// -----------------------------------------------------------------------------
// Path parameters
// -----------------------------------------------------------------------------

/// Validate the path identifier before passing it to the service (L16).
fn session_id(raw: String) -> Result<SessionId> {
    SessionId::new(raw)
        .ok_or_else(|| Problem::new(&error::INVALID_PARAMETER, "Session ID must not be empty"))
}

// -----------------------------------------------------------------------------
// Inventory provisioning
// -----------------------------------------------------------------------------

impl JsonInput for ValidatedInventory {
    type Raw = SessionInventory;
    const DETAIL: &'static str = "Invalid inventory configuration";
}

/// Creates the session inventory on the first PUT and accepts identical retries (L11).
/// A different configuration for the same session produces a conflict.
pub(crate) async fn provision_session_inventory(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    payload: Result<ValidatedJson<ValidatedInventory>>,
) -> Result<Response> {
    version(&headers)?;
    let ValidatedJson(configuration) = payload?;

    let session = session_id(id)?;
    let (status, configuration_version) =
        match provision_inventory(&app.db, &session, &configuration).await? {
            ProvisioningOutcome::Created(version) => (StatusCode::CREATED, version),
            ProvisioningOutcome::Unchanged(version) => (StatusCode::OK, version),
            ProvisioningOutcome::Conflict => {
                return Err(Problem::new(
                    &error::INVENTORY_CONFIGURATION_CONFLICT,
                    "Session already has a different configuration",
                ));
            }
        };

    let response = json!({
        "sessionId": session,
        "configurationVersion": configuration_version,
        "state": "READY"
    });

    if status == StatusCode::CREATED {
        return Ok((
            status,
            [
                ("location", format!("/sessions/{session}/seats")),
                ("cache-control", "no-store".to_owned()),
            ],
            Json(response),
        )
            .into_response());
    }

    Ok((status, [("cache-control", "no-store")], Json(response)).into_response())
}

// -----------------------------------------------------------------------------
// Pagination extractor
// -----------------------------------------------------------------------------

#[derive(Deserialize)]
pub(crate) struct Page {
    #[serde(default = "page_limit")]
    limit: i64,
    cursor: Option<String>,
    sector: Option<String>,
}

/// Sets the default page size to 50 seats when the client omits the limit.
fn page_limit() -> i64 {
    50
}

/// Parses seat-map pagination at the HTTP boundary (L10).
pub(crate) struct Pagination {
    limit: usize,
    cursor: SeatPageCursor,
    sector: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for Pagination {
    type Rejection = Problem;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &S,
    ) -> std::result::Result<Self, Self::Rejection> {
        let Query(page) = Query::<Page>::from_request_parts(parts, state)
            .await
            .map_err(|_| Problem::new(&error::INVALID_PARAMETER, "Invalid query parameters"))?;

        if page.limit < 1 {
            return Err(
                Problem::new(&error::VALIDATION_FAILED, "Limit must be positive").with_errors(
                    vec![FieldViolation::new(
                        "limit",
                        "invalid_value",
                        "must be at least 1",
                    )],
                ),
            );
        }

        let cursor = decode_cursor(page.cursor.as_deref());

        Ok(Self {
            limit: page.limit.min(100) as usize,
            cursor,
            sector: page.sector,
        })
    }
}

/// Accept both seat cursors and legacy offsets (L11, L18).
fn decode_cursor(raw: Option<&str>) -> SeatPageCursor {
    match raw {
        None => SeatPageCursor::First,
        Some(encoded) => {
            let decoded = URL_SAFE_NO_PAD
                .decode(encoded)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok());

            match decoded.as_deref() {
                Some(value) if value.starts_with("seat:") && value.len() > 5 => {
                    SeatPageCursor::AfterSeat(value[5..].to_owned())
                }
                Some(value) => match value.parse::<usize>() {
                    Ok(offset) => SeatPageCursor::LegacyOffset(offset),
                    Err(_) => SeatPageCursor::Invalid,
                },
                None => SeatPageCursor::Invalid,
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Seat availability
// -----------------------------------------------------------------------------

/// Lists seats with their current availability, with optional sector filtering and cursor pagination.
pub(crate) async fn seats(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    pagination: std::result::Result<Pagination, Problem>,
) -> Result<Response> {
    version(&headers)?;
    let Pagination {
        limit,
        cursor,
        sector,
    } = pagination?;

    let session = session_id(id)?;
    let (configuration_version, items, next_seat_id) =
        match get_seat_page(&app.db, &session, sector.as_deref(), cursor, limit).await? {
            SeatPageOutcome::Found {
                configuration_version,
                items,
                next_seat_id,
            } => (configuration_version, items, next_seat_id),
            SeatPageOutcome::InventoryNotFound => {
                return Err(Problem::new(
                    &error::INVENTORY_NOT_FOUND,
                    "Inventory not found",
                ));
            }
            SeatPageOutcome::InvalidCursor => {
                return Err(Problem::new(
                    &error::INVALID_PARAMETER,
                    "Invalid pagination cursor",
                ));
            }
        };

    let items: Vec<_> = items
        .into_iter()
        .map(|seat| {
            let status = match seat.availability {
                SeatAvailability::Free => "FREE",
                SeatAvailability::Held => "HELD",
            };
            json!({
                "seatId": seat.seat_id,
                "sector": seat.sector,
                "row": seat.row,
                "number": seat.number,
                "price": seat.price,
                "status": status
            })
        })
        .collect();

    // Return no-store because seat availability can change between requests (L11).
    // The hold transaction decides whether a seat can actually be reserved.
    let page = json!({
        "sessionId": session,
        "configurationVersion": configuration_version,
        "items": items,
        "nextCursor": next_seat_id.map(|seat_id| URL_SAFE_NO_PAD.encode(format!("seat:{seat_id}"))),
        "limit": limit
    });

    Ok(([("cache-control", "no-store")], Json(page)).into_response())
}
