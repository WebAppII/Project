//! HTTP handlers for order cancellations (L10, L12, L13).

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
};

use super::service::{CancellationCaller, CancellationCommand, get_visible_cancellation};
use super::validation::CancellationRequest;
use crate::auth::VerifiedAdmin;
use crate::domain::{OrderId, ReadScope};
use crate::error::{self, Problem, Result};
use crate::http::extract::ValidatedJson;
use crate::http::headers::{etag, idempotency_key};
use crate::request_id::RequestContext;
use crate::state::App;
use axum::http::{HeaderMap, StatusCode};

// -----------------------------------------------------------------------------
// GET /orders/{order_id}/cancellation
// -----------------------------------------------------------------------------

/// Return cancellation progress to the order owner or an administrator (L24).
///
/// Missing cancellations and inaccessible orders produce the same response.
pub(crate) async fn get(
    State(app): State<Arc<App>>,
    Extension(scope): Extension<ReadScope>,
    Path(id): Path<String>,
) -> Result<Response> {
    let missing = || Problem::new(&error::CANCELLATION_NOT_FOUND, "Cancellation not found");

    let order = OrderId::parse(&id).ok_or_else(missing)?;

    let cancellation = get_visible_cancellation(&app.db, order, &scope)
        .await?
        .ok_or_else(missing)?;

    Ok(([(header::CACHE_CONTROL, "no-store")], Json(cancellation)).into_response())
}

// -----------------------------------------------------------------------------
// Cancellation request preparation (L11, L12, L24)
// -----------------------------------------------------------------------------

/// A cancellation needs a single strong order ETag. Compare it only after
/// the service has checked for an accepted replay.
pub(super) struct OrderPrecondition(HeaderMap);

impl OrderPrecondition {
    pub(super) fn matches(&self, version: u32) -> bool {
        let mut values = self.0.get_all(header::IF_MATCH).iter();
        let Some(value) = values.next() else {
            return false;
        };
        values.next().is_none() && value.as_bytes().trim_ascii() == etag(version).as_bytes()
    }
}

/// Derive the caller from verified extensions, never from the JSON body.
pub(super) fn cancellation_input(
    scope: ReadScope,
    admin: Option<VerifiedAdmin>,
    id: &str,
    headers: &HeaderMap,
    context: RequestContext,
    payload: Result<ValidatedJson<CancellationRequest>>,
) -> Result<(CancellationCommand, OrderPrecondition)> {
    let caller = match scope {
        ReadScope::Own(customer) => CancellationCaller::Customer(customer),
        ReadScope::All => {
            let VerifiedAdmin(subject) = admin
                .ok_or_else(|| Problem::new(&error::FORBIDDEN, "Missing administrator identity"))?;
            CancellationCaller::Administrator(subject)
        }
    };
    let key = idempotency_key(headers)?;
    if !headers.contains_key(header::IF_MATCH) {
        return Err(Problem::new(
            &error::PRECONDITION_REQUIRED,
            "Supply the current order ETag in If-Match",
        ));
    }
    let mut tags = HeaderMap::new();
    for tag in headers.get_all(header::IF_MATCH).iter() {
        tags.append(header::IF_MATCH, tag.clone());
    }
    let ValidatedJson(input) = payload?;
    let order_id = OrderId::parse(id)
        .ok_or_else(|| Problem::new(&error::ORDER_NOT_FOUND, "Order not found"))?;
    Ok((
        CancellationCommand {
            caller,
            order_id,
            key,
            input,
            correlation_id: context.request_id,
        },
        OrderPrecondition(tags),
    ))
}

// -----------------------------------------------------------------------------
// POST /orders/{id}/cancellation (L11, L12, L24)
// -----------------------------------------------------------------------------

/// Return the accepted representation only after a successful local commit.
pub(crate) async fn submit(
    State(app): State<Arc<App>>,
    Extension(gate): Extension<super::ports::TicketingGate>,
    Extension(scope): Extension<ReadScope>,
    admin: Option<Extension<VerifiedAdmin>>,
    (Extension(context), Path(id)): (Extension<RequestContext>, Path<String>),
    headers: HeaderMap,
    payload: Result<ValidatedJson<CancellationRequest>>,
) -> Result<Response> {
    let (cmd, condition) =
        cancellation_input(scope, admin.map(|a| a.0), &id, &headers, context, payload)?;
    let value = super::service::request_cancellation(
        &app.db,
        &cmd,
        |version| condition.matches(version),
        &gate,
    )
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        [
            (
                header::LOCATION,
                format!("/orders/{}/cancellation", value.order_id),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        Json(value),
    )
        .into_response())
}
