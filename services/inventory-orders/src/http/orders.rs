//! HTTP handlers for creating orders from holds and reading them as their owner.

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

use crate::error::{self, Problem, Result};
use crate::http::holds::{customer_id, idempotency_key};
use crate::{App, body, version};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CreateOrder {
    hold_id: String,
}

/// Builds the `201 Created` response with a `Location` header (L11).
/// A replay uses the original order ID and produces the same response.
fn created(id: i64) -> Response {
    let order_id = format!("ord_{id}");
    (
        StatusCode::CREATED,
        [
            ("location", format!("/orders/{order_id}")),
            ("cache-control", "no-store".to_owned()),
        ],
        Json(json!({"orderId":order_id,"state":"PENDING_PAYMENT"})),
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
    let hold_id = request
        .hold_id
        .strip_prefix("hold_")
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or(Problem::new(&error::HOLD_NOT_FOUND, "Hold not found"))?;
    let order_id =
        crate::service::create_order(&app.db, &customer, &key, hold_id, &request.hold_id).await?;
    Ok(created(order_id))
}

/// Returns the order details if the order belongs to the authenticated customer.
pub(crate) async fn get(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    version(&headers)?;
    let customer = customer_id(&app, &headers).await?;
    let id = id
        .strip_prefix("ord_")
        .and_then(|id| id.parse::<i64>().ok())
        .ok_or(Problem::new(&error::ORDER_NOT_FOUND, "Order not found"))?;
    let order = crate::service::get_customer_order(&app.db, id, &customer)
        .await?
        .ok_or(Problem::new(&error::ORDER_NOT_FOUND, "Order not found"))?;
    Ok((
        [("cache-control", "no-store"), ("etag", "\"1\"")],
        Json(order),
    )
        .into_response())
}
