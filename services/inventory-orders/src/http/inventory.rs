//! HTTP handlers for session inventory provisioning and seat availability.

use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::json;

use crate::domain::SessionId;
use crate::error::{self, Problem, Result};
use crate::service::{
    FieldViolation, ProvisioningOutcome, SeatAvailability, SeatPageOutcome, SessionInventory,
    get_seat_page, provision_inventory,
};
use crate::{App, body, version};

/// Creates the session inventory on the first PUT and accepts identical retries (L11).
/// A different configuration for the same session produces a conflict.
pub(crate) async fn provision_session_inventory(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    payload: std::result::Result<Json<SessionInventory>, JsonRejection>,
) -> Result<Response> {
    version(&headers)?;
    let configuration = body(payload)?;

    let (status, configuration_version) =
        match provision_inventory(&app.db, &SessionId::new(id.clone()), &configuration).await? {
            ProvisioningOutcome::Created(version) => (StatusCode::CREATED, version),
            ProvisioningOutcome::Unchanged(version) => (StatusCode::OK, version),
            ProvisioningOutcome::Conflict => {
                return Err(Problem::new(
                    &error::INVENTORY_CONFIGURATION_CONFLICT,
                    "Session already has a different configuration",
                ));
            }
            ProvisioningOutcome::InvalidConfiguration(violations) => {
                return Err(Problem::new(
                    &error::VALIDATION_FAILED,
                    "Invalid inventory configuration",
                )
                .with_errors(violations));
            }
        };

    let response = json!({
        "sessionId": id,
        "configurationVersion": configuration_version,
        "state": "READY"
    });

    if status == StatusCode::CREATED {
        return Ok((
            status,
            [
                ("location", format!("/sessions/{id}/seats")),
                ("cache-control", "no-store".to_owned()),
            ],
            Json(response),
        )
            .into_response());
    }

    Ok((status, [("cache-control", "no-store")], Json(response)).into_response())
}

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

/// Lists seats with their current availability, with optional sector filtering and cursor pagination.
pub(crate) async fn seats(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    query: std::result::Result<Query<Page>, QueryRejection>,
) -> Result<Response> {
    version(&headers)?;
    let Query(page) =
        query.map_err(|_| Problem::new(&error::INVALID_PARAMETER, "Invalid query parameters"))?;
    if page.limit < 1 {
        return Err(
            Problem::new(&error::VALIDATION_FAILED, "Limit must be positive").with_errors(vec![
                FieldViolation::new("limit", "invalid_value", "must be at least 1"),
            ]),
        );
    }

    let limit = page.limit.min(100) as usize;
    // The cursor encodes an offset into the filtered and sorted seat list (L11).
    let offset = page.cursor.as_deref().map_or(Some(0), |cursor| {
        String::from_utf8(URL_SAFE_NO_PAD.decode(cursor).ok()?)
            .ok()?
            .parse::<usize>()
            .ok()
    });

    let (configuration_version, items, next_offset) = match get_seat_page(
        &app.db,
        &SessionId::new(id.clone()),
        page.sector.as_deref(),
        offset,
        limit,
    )
    .await?
    {
        SeatPageOutcome::Found {
            configuration_version,
            items,
            next_offset,
        } => (configuration_version, items, next_offset),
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
                "price": { "amount": seat.price_amount, "currency": "EUR" },
                "status": status
            })
        })
        .collect();

    // Return no-store because seat availability can change between requests (L11).
    // The hold transaction decides whether a seat can actually be reserved.
    let page = json!({
        "sessionId": id,
        "configurationVersion": configuration_version,
        "items": items,
        "nextCursor": next_offset.map(|offset| URL_SAFE_NO_PAD.encode(offset.to_string())),
        "limit": limit
    });

    Ok(([("cache-control", "no-store")], Json(page)).into_response())
}
