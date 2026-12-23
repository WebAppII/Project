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
use crate::domain::{CustomerId, HoldId, OrderId, ReadScope};
use crate::error::{self, Problem, Result};
use crate::http::extract::body;
use crate::http::headers::{conditional_json, idempotency_key};
use crate::request_id::RequestContext;
use crate::state::App;

use super::service::{create_order, get_ticket_order_context, get_visible_order};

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

// -----------------------------------------------------------------------------
// GET /orders (L12, L18, L24)
// -----------------------------------------------------------------------------

#[derive(Deserialize)]
pub(crate) struct HistoryQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

fn invalid_cursor() -> Problem {
    Problem::new(&error::INVALID_PARAMETER, "Invalid pagination cursor")
}

pub(crate) async fn list(
    State(app): State<Arc<App>>,
    Extension(AuthenticatedCustomer(customer)): Extension<AuthenticatedCustomer>,
    query: std::result::Result<
        axum::extract::Query<HistoryQuery>,
        axum::extract::rejection::QueryRejection,
    >,
) -> Result<Response> {
    use crate::service::FieldViolation;
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as codec};

    let axum::extract::Query(query) =
        query.map_err(|_| Problem::new(&error::INVALID_PARAMETER, "Invalid query parameters"))?;
    let limit = query.limit.unwrap_or(50);
    if limit < 1 {
        return Err(
            Problem::new(&error::VALIDATION_FAILED, "Limit must be positive").with_errors(vec![
                FieldViolation::new("limit", "invalid_value", "must be at least 1"),
            ]),
        );
    }
    let limit = limit.min(100) as u8;
    let after = query
        .cursor
        .map(|raw| {
            let bytes: [u8; 8] = codec
                .decode(raw)
                .ok()
                .and_then(|v| v.try_into().ok())
                .ok_or_else(invalid_cursor)?;
            OrderId::new(i64::from_be_bytes(bytes)).ok_or_else(invalid_cursor)
        })
        .transpose()?;
    let page = super::service::list_orders(&app.db, &customer, after, limit)
        .await?
        .ok_or_else(invalid_cursor)?;
    let next = page.next.map(|id| codec.encode(id.number().to_be_bytes()));
    Ok((
        [("cache-control", "no-store")],
        Json(json!({
            "items":page.items,"nextCursor":next,"limit":limit
        })),
    )
        .into_response())
}

// -----------------------------------------------------------------------------
// GET /internal/orders/{order_id}/ticket-context (L12, L24)
// -----------------------------------------------------------------------------

/// Customer identity supplied by the authenticated Ticketing service.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TicketContextQuery {
    customer_id: String,
}

/// Returns the order context required by Ticketing after checking ownership.
///
/// The service JWT authenticates Ticketing. The customerId query parameter
/// identifies the customer whose order is being requested (L24).
pub(crate) async fn ticket_context(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    query: std::result::Result<
        axum::extract::Query<TicketContextQuery>,
        axum::extract::rejection::QueryRejection,
    >,
) -> Result<Response> {
    use crate::service::FieldViolation;

    let axum::extract::Query(query) = query.map_err(|_| {
        Problem::new(
            &error::INVALID_PARAMETER,
            "A customerId query parameter is required",
        )
    })?;

    // Enforce the identifier format declared in OpenAPI (L14, L16).
    let customer = CustomerId::new(query.customer_id.as_str())
        .filter(|_| {
            query
                .customer_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
        .ok_or_else(|| {
            Problem::new(&error::VALIDATION_FAILED, "Invalid customer identifier").with_errors(
                vec![FieldViolation::new(
                    "customerId",
                    "invalid_value",
                    "must contain only letters, digits, underscores or hyphens",
                )],
            )
        })?;

    let missing = || Problem::new(&error::ORDER_NOT_FOUND, "Order not found");

    let order_id = OrderId::parse(&id).ok_or_else(missing)?;

    let context = get_ticket_order_context(&app.db, order_id, &customer)
        .await?
        .ok_or_else(missing)?;

    Ok(([("cache-control", "no-store")], Json(context)).into_response())
}
