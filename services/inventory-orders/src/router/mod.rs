//! Axum routes and middleware ordering (L10, L12).
use crate::auth::require_inventory_provisioner;
use crate::config::CorsConfig;
use crate::error::Problem;
use crate::state::App;
use crate::{auth, cors, error, holds, inventory, orders, request_id};
use axum::{
    Json, Router,
    middleware::{self, from_fn_with_state},
    routing::{get, post, put},
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tower_http::catch_panic::CatchPanicLayer;
/// Reports that Inventory & Orders is up for the Docker health check.
async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "UP",
        "service": "inventory-orders"
    }))
}

/// Rejects excess requests immediately instead of queueing them (L04).
async fn limit_concurrent_requests(
    axum::extract::State(permits): axum::extract::State<std::sync::Arc<tokio::sync::Semaphore>>,
    request: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let Ok(_permit) = permits.try_acquire() else {
        return Problem::new(
            &error::SERVICE_OVERLOADED,
            "Too many requests are already in progress",
        )
        .into_response();
    };

    next.run(request).await
}

// Size JSON body limits for each operation (L12).
const CUSTOMER_COMMAND_MAX_BYTES: usize = 8 * 1024;
const INVENTORY_PROVISIONING_MAX_BYTES: usize = 2 * 1024 * 1024;

pub(crate) fn router(app: App, request_timeout: Duration, cors: &CorsConfig) -> Router {
    let verifier = app.verifier.clone();

    let customer_routes = Router::new()
        .route(
            "/sessions/{id}/holds",
            post(holds::http::hold).layer(axum::extract::DefaultBodyLimit::max(
                CUSTOMER_COMMAND_MAX_BYTES,
            )),
        )
        .route("/holds/{id}", get(holds::http::get_hold))
        .route(
            "/orders",
            post(orders::http::create).layer(axum::extract::DefaultBodyLimit::max(
                CUSTOMER_COMMAND_MAX_BYTES,
            )),
        )
        .route("/orders/{id}", get(orders::http::get))
        .route_layer(from_fn_with_state(verifier.clone(), auth::require_customer));

    // Apply the provisioner role check only to the internal inventory route.
    let internal_routes = Router::new()
        .route(
            "/internal/sessions/{session_id}/inventory",
            put(inventory::http::provision_session_inventory).layer(
                axum::extract::DefaultBodyLimit::max(INVENTORY_PROVISIONING_MAX_BYTES),
            ),
        )
        .route_layer(from_fn_with_state(
            verifier.clone(),
            require_inventory_provisioner,
        ));

    Router::new()
        .route("/health", get(health))
        .route("/sessions/{id}/seats", get(inventory::http::seats))
        .merge(customer_routes)
        .merge(internal_routes)
        .fallback(error::route_not_found)
        .method_not_allowed_fallback(error::method_not_allowed)
        // Layers run outside-in from the last one: problems are rendered for timeouts and panics too
        .layer(CatchPanicLayer::custom(error::panic_to_problem))
        .layer(from_fn_with_state(request_timeout, error::enforce_timeout))
        .layer(from_fn_with_state(
            std::sync::Arc::new(tokio::sync::Semaphore::new(64)),
            limit_concurrent_requests,
        ))
        .layer(middleware::from_fn(error::render_problems))
        // Handle CORS preflights before authentication.
        .layer(cors::layer(cors).unwrap_or_default())
        .layer(middleware::from_fn(request_id::correlate))
        .with_state(Arc::new(app))
}

#[cfg(test)]
mod tests;
