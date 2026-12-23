//! Axum routes and middleware ordering (L10, L12).

use crate::{
    auth, cancellations,
    config::CorsConfig,
    cors,
    error::{self, Problem},
    holds, inventory, orders, request_id, sales,
    state::App,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    middleware::{self, Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;

// -----------------------------------------------------------------------------
// Request limits
// -----------------------------------------------------------------------------

const MAX_CONCURRENT_REQUESTS: usize = 64;
// Size JSON body limits for each operation (L12).
const CUSTOMER_COMMAND_MAX_BYTES: usize = 8 * 1024;
const INVENTORY_PROVISIONING_MAX_BYTES: usize = 2 * 1024 * 1024;

// -----------------------------------------------------------------------------
// Health check and admission control
// -----------------------------------------------------------------------------

/// Reports that Inventory & Orders is up for the Docker health check.
async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "UP",
        "service": "inventory-orders"
    }))
}

/// Rejects excess requests immediately instead of queueing them (L04).
async fn limit_concurrent_requests(
    State(permits): State<Arc<Semaphore>>,
    request: Request,
    next: Next,
) -> Response {
    let Ok(_permit) = permits.try_acquire() else {
        return Problem::new(
            &error::SERVICE_OVERLOADED,
            "Too many requests are already in progress",
        )
        .into_response();
    };

    next.run(request).await
}

// -----------------------------------------------------------------------------
// Routes and middleware
// -----------------------------------------------------------------------------

/// Restricts each role check to its protected routes (L10, L24).
pub(crate) fn router(app: App, request_timeout: Duration, cors: &CorsConfig) -> Router {
    // Keep cancellation writes disabled until the real adapter is connected.
    router_with_ticketing(app, request_timeout, cors, None)
}

pub(crate) fn router_with_ticketing(
    app: App,
    request_timeout: Duration,
    cors: &CorsConfig,
    ticketing: Option<cancellations::ports::TicketingGate>,
) -> Router {
    let verifier = app.verifier.clone();
    let mut cancellation = get(cancellations::http::get);
    if let Some(gate) = ticketing {
        cancellation = cancellation
            .post(cancellations::http::submit)
            .layer::<_, std::convert::Infallible>(axum::Extension(gate))
            .layer(DefaultBodyLimit::max(CUSTOMER_COMMAND_MAX_BYTES));
    }

    let customer_routes = Router::new()
        .route(
            "/sessions/{id}/holds",
            post(holds::http::hold).layer(DefaultBodyLimit::max(CUSTOMER_COMMAND_MAX_BYTES)),
        )
        .route("/holds/{id}", delete(holds::http::release))
        .route(
            "/orders",
            get(orders::http::list)
                .post(orders::http::create)
                .layer(DefaultBodyLimit::max(CUSTOMER_COMMAND_MAX_BYTES)),
        )
        .route_layer(from_fn_with_state(verifier.clone(), auth::require_customer));

    // Customers can read their own holds, orders and cancellations. Administrators can read all (L24).
    let read_routes = Router::new()
        .route("/holds/{id}", get(holds::http::get_hold))
        .route("/orders/{id}", get(orders::http::get))
        .route("/orders/{id}/cancellation", cancellation)
        .route_layer(from_fn_with_state(
            verifier.clone(),
            auth::require_customer_or_admin,
        ));

    // Restrict sales summaries to organisers and administrators (L24).
    let sales_routes = Router::new()
        .route(
            "/organiser/sessions/{session_id}/sales-summary",
            get(sales::http::summary),
        )
        .route_layer(from_fn_with_state(
            verifier.clone(),
            auth::require_organiser_or_admin,
        ));

    // Restrict order context lookup to the Ticketing service (L24).
    let ticketing_routes = Router::new()
        .route(
            "/internal/orders/{order_id}/ticket-context",
            get(orders::http::ticket_context),
        )
        .route_layer(from_fn_with_state(
            verifier.clone(),
            auth::require_ticketing_service,
        ));

    // Apply the provisioner role check only to the internal inventory route.
    let internal_routes = Router::new()
        .route(
            "/internal/sessions/{session_id}/inventory",
            put(inventory::http::provision_session_inventory)
                .layer(DefaultBodyLimit::max(INVENTORY_PROVISIONING_MAX_BYTES)),
        )
        .route_layer(from_fn_with_state(
            verifier,
            auth::require_inventory_provisioner,
        ));

    let app = Router::new()
        .route("/health", get(health))
        .route("/sessions/{id}/seats", get(inventory::http::seats))
        .merge(customer_routes)
        .merge(read_routes)
        .merge(sales_routes)
        .merge(ticketing_routes)
        .merge(internal_routes)
        .fallback(error::route_not_found)
        .method_not_allowed_fallback(error::method_not_allowed)
        // ServiceBuilder runs request layers from top to bottom (L10).
        .layer(
            ServiceBuilder::new()
                // Handle preflight before authentication when CORS is enabled.
                .option_layer(cors::layer(cors))
                // Render overload, timeout and panic responses as problems (L13).
                .layer(middleware::from_fn(error::render_problems))
                .layer(from_fn_with_state(
                    Arc::new(Semaphore::new(MAX_CONCURRENT_REQUESTS)),
                    limit_concurrent_requests,
                ))
                .layer(from_fn_with_state(request_timeout, error::enforce_timeout))
                .layer(CatchPanicLayer::custom(error::panic_to_problem)),
        )
        .with_state(Arc::new(app));

    // Assign the request ID before tracing and keep timeouts observable (L10).
    request_id::with_correlation(app)
}

#[cfg(test)]
mod tests;
