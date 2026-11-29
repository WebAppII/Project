//! HTTP handlers for creating orders from holds and reading them as their owner.

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

use crate::domain::{HoldId, OrderId};
use crate::error::{self, Problem, Result};
use crate::http::holds::{customer_id, etag, idempotency_key};
use crate::{App, body, version};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CreateOrder {
    // Read as text, so that an id of another form is a hold that does not exist (404), as before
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

/// Handles order creation by passing the customer's hold and idempotency key to the service layer.
pub(crate) async fn create(
    State(app): State<App>,
    headers: HeaderMap,
    payload: std::result::Result<Json<CreateOrder>, JsonRejection>,
) -> Result<Response> {
    version(&headers)?;
    let customer = customer_id(&app, &headers).await?;
    let key = idempotency_key(&headers)?;
    let request = body(payload)?;
    let hold = HoldId::parse(&request.hold_id)
        .ok_or(Problem::new(&error::HOLD_NOT_FOUND, "Hold not found"))?;
    let order = crate::service::create_order(&app.db, &customer, &key, hold).await?;
    Ok(created(order))
}

/// Returns the order details if the order belongs to the authenticated customer.
pub(crate) async fn get(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    version(&headers)?;
    let customer = customer_id(&app, &headers).await?;
    let missing = || Problem::new(&error::ORDER_NOT_FOUND, "Order not found");
    let id = OrderId::parse(&id).ok_or_else(missing)?;
    let order = crate::service::get_customer_order(&app.db, id, &customer)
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
