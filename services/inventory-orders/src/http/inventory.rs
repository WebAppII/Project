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
use serde_json::{Value, json};

use crate::error::{self, Problem, Result};
use crate::{App, body, version};

/// Creates the session inventory, accepts identical retries, and rejects conflicting configurations.
pub(crate) async fn provision_session_inventory(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
    payload: std::result::Result<Json<Value>, JsonRejection>,
) -> Result<Response> {
    version(&headers)?;
    let data = body(payload)?;

    let configuration_version = crate::service::validate_configuration(&data).ok_or(
        Problem::new(&error::VALIDATION_FAILED, "Invalid inventory configuration"),
    )?;

    let created = crate::store::insert_configuration(&app.db, &id, &data).await?;

    let response = json!({
        "sessionId": id,
        "configurationVersion": configuration_version,
        "state": "READY"
    });

    if created {
        return Ok((
            StatusCode::CREATED,
            [
                ("location", format!("/sessions/{id}/seats")),
                ("cache-control", "no-store".to_owned()),
            ],
            Json(response),
        )
            .into_response());
    }

    if configuration(&app, &id).await? == data {
        return Ok(([("cache-control", "no-store")], Json(response)).into_response());
    }

    Err(Problem::new(
        &error::INVENTORY_CONFIGURATION_CONFLICT,
        "Session already has a different configuration",
    ))
}

/// Loads the stored configuration for a session or returns 404 if it is missing.
async fn configuration(app: &App, id: &str) -> Result<Value> {
    crate::store::configuration(&app.db, id)
        .await?
        .ok_or(Problem::new(
            &error::INVENTORY_NOT_FOUND,
            "Inventory not found",
        ))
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
        return Err(Problem::new(
            &error::VALIDATION_FAILED,
            "Limit must be positive",
        ));
    }

    let limit = page.limit.min(100) as usize;
    let config = configuration(&app, &id).await?;
    let claimed = crate::store::claimed_seats(&app.db, &id).await?;

    let mut seats: Vec<&Value> = config["seats"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|seat| {
            page.sector
                .as_ref()
                .is_none_or(|sector| seat["sector"] == sector.as_str())
        })
        .collect();
    seats.sort_by_key(|seat| ["sector", "row", "number", "seatId"].map(|key| seat[key].as_str()));

    let offset = page
        .cursor
        .as_deref()
        .map_or(Some(0), |cursor| {
            String::from_utf8(URL_SAFE_NO_PAD.decode(cursor).ok()?)
                .ok()?
                .parse::<usize>()
                .ok()
        })
        .filter(|offset| *offset <= seats.len());

    let Some(offset) = offset else {
        return Err(Problem::new(
            &error::INVALID_PARAMETER,
            "Invalid pagination cursor",
        ));
    };

    let end = (offset + limit).min(seats.len());
    let items: Vec<_> = seats[offset..end]
        .iter()
        .map(|seat| {
            let held = claimed.iter().any(|id| seat["seatId"] == id.as_str());
            json!({
                "seatId": seat["seatId"],
                "sector": seat["sector"],
                "row": seat["row"],
                "number": seat["number"],
                "status": if held { "HELD" } else { "FREE" },
                "price": seat["unitPrice"]
            })
        })
        .collect();

    // Availability changes with every hold, so caches must not keep it (allocation is decided by createHold)
    let page = json!({
        "sessionId": id,
        "configurationVersion": config["configurationVersion"],
        "items": items,
        "nextCursor": (end < seats.len()).then(|| URL_SAFE_NO_PAD.encode(end.to_string())),
        "limit": limit
    });
    Ok(([("cache-control", "no-store")], Json(page)).into_response())
}
