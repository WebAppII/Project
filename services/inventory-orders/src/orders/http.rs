//! HTTP handlers for creating orders from holds and reading them as their owner.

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
use crate::domain::{CustomerId, HoldId, OrderId};
use crate::error::{self, Problem, Result};
use crate::holds::http::{etag, idempotency_key};
use crate::http::extract::body;
use crate::request_id::RequestContext;
use crate::state::App;

use super::service::{create_order, get_customer_order};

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
    let order = create_order(
        &app.db,
        &CustomerId::new(customer),
        &key,
        hold,
        &context.request_id,
    )
    .await?;
    Ok(created(order))
}

/// Returns the order details if the order belongs to the authenticated customer.
pub(crate) async fn get(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Extension(AuthenticatedCustomer(customer)): Extension<AuthenticatedCustomer>,
) -> Result<Response> {
    let missing = || Problem::new(&error::ORDER_NOT_FOUND, "Order not found");
    let id = OrderId::parse(&id).ok_or_else(missing)?;
    let order = get_customer_order(&app.db, id, &CustomerId::new(customer))
        .await?
        .ok_or_else(missing)?;
    Ok((
        [
            ("cache-control", "no-store".to_owned()),
            ("etag", etag(order.version)),
        ],
        Json(order),
    )
        .into_response())
}
