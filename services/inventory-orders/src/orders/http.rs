//! Create orders from customer holds and read orders within the caller’s scope (L10, L24).

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

use crate::auth::AuthenticatedCustomer;
use crate::domain::{HoldId, OrderId, ReadScope};
use crate::error::{self, Problem, Result};
use crate::http::extract::body;
use crate::http::headers::{conditional_json, idempotency_key};
use crate::request_id::RequestContext;
use crate::state::App;

use super::service::{create_order, get_visible_order};

// -----------------------------------------------------------------------------
// Order creation (L11, L12)
// -----------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CreateOrder {
    // Read as text so an unrecognised hold ID still returns 404.
    hold_id: String,
}

/// Builds the `201 Created` response with a `Location` header (L11).
/// A replay uses the original order ID and produces the same response.
fn created(order: OrderId) -> Response {
    (
        StatusCode::CREATED,
        [
            ("location", format!("/orders/{order}")),
            ("cache-control", "no-store".to_owned()),
        ],
        Json(json!({"orderId": order, "state": "PENDING_PAYMENT"})),
    )
        .into_response()
}

/// Creates an order from the authenticated customer's hold.
/// Passes the request ID to the service for the durable payment task (L25).
pub(crate) async fn create(
    State(app): State<Arc<App>>,
    Extension(context): Extension<RequestContext>,
    Extension(AuthenticatedCustomer(customer)): Extension<AuthenticatedCustomer>,
    headers: HeaderMap,
    payload: std::result::Result<Json<CreateOrder>, JsonRejection>,
) -> Result<Response> {
    let key = idempotency_key(&headers)?;
    let request = body(payload)?;
    let hold = HoldId::parse(&request.hold_id)
        .ok_or(Problem::new(&error::HOLD_NOT_FOUND, "Hold not found"))?;
    let order = create_order(&app.db, &customer, &key, hold, &context.request_id).await?;
    if let Some(redis) = &app.leases {
        redis.flush(&app.db, hold.number()).await;
    }
    Ok(created(order))
}

// -----------------------------------------------------------------------------
// Order lookup (L11, L24)
// -----------------------------------------------------------------------------

/// Return the same 404 for missing orders and orders outside the caller’s scope (L24).
pub(crate) async fn get(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Extension(scope): Extension<ReadScope>,
    headers: HeaderMap,
) -> Result<Response> {
    let missing = || Problem::new(&error::ORDER_NOT_FOUND, "Order not found");
    let id = OrderId::parse(&id).ok_or_else(missing)?;
    let order = get_visible_order(&app.db, id, &scope)
        .await?
        .ok_or_else(missing)?;
    Ok(conditional_json(&headers, order.version, order))
}
