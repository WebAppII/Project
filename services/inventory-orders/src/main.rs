//! Starts Inventory & Orders, applies database migrations, and configures the HTTP routes.

mod auth;
mod cors;
mod error;
mod http;
mod orders;
mod service;
mod store;

use axum::{
    Json, Router,
    extract::rejection::JsonRejection,
    http::HeaderMap,
    middleware::{self, from_fn_with_state},
    routing::{get, post, put},
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{net::SocketAddr, time::Duration};
use tower_http::catch_panic::CatchPanicLayer;

use crate::auth::{JwtVerifier, require_inventory_provisioner};
use crate::error::{Problem, Result};

#[derive(Clone)]
struct App {
    db: PgPool,
    verifier: JwtVerifier,
}

/// Accepts API version 1.0 or an omitted version header.
fn version(headers: &HeaderMap) -> Result<()> {
    if headers
        .get("x-api-version")
        .is_some_and(|value| value != "1.0")
    {
        return Err(Problem::new(
            &error::UNSUPPORTED_API_VERSION,
            "Supported X-API-Version is 1.0",
        ));
    }
    Ok(())
}

/// Extracts the parsed JSON body and converts Axum rejections into API errors.
fn body<T>(payload: std::result::Result<Json<T>, JsonRejection>) -> Result<T> {
    payload.map(|Json(value)| value).map_err(Problem::from)
}

/// Parses a EUR amount into integer cents with overflow checks.
fn price(value: &Value) -> Option<u64> {
    if value["currency"] != "EUR" {
        return None;
    }
    let (units, cents) = value["amount"].as_str()?.split_once('.')?;
    if (units.len() > 1 && units.starts_with('0'))
        || cents.len() != 2
        || !units
            .bytes()
            .chain(cents.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    units
        .parse::<u64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(cents.parse().ok()?)
}

/// Reports that Inventory & Orders is up for the Docker health check.
async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "UP",
        "service": "inventory-orders"
    }))
}

/// Connects to PostgreSQL, applies migrations, and starts the Axum server.
#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .unwrap_or_else(|_| "8082".to_string())
        .parse()
        .expect("PORT must be a valid port number");

    let database_url = std::env::var("DATABASE_URL")?;
    // Timeout budget (L13): the caller (Catalogue) waits 5 s, so this service gives up earlier,
    // and waiting for a pooled connection takes only part of the request budget.
    let request_timeout = Duration::from_millis(env_millis("REQUEST_TIMEOUT_MS", 4000));
    let db = PgPoolOptions::new()
        .max_connections(12)
        .acquire_timeout(Duration::from_millis(env_millis(
            "DB_ACQUIRE_TIMEOUT_MS",
            3000,
        )))
        .connect(&database_url)
        .await?;

    sqlx::migrate!().run(&db).await?;

    let verifier = JwtVerifier::from_env()?;

    // Apply the provisioner role check only to the internal inventory route.
    let internal_routes = Router::new()
        .route(
            "/internal/sessions/{session_id}/inventory",
            put(http::inventory::provision_session_inventory),
        )
        .route_layer(from_fn_with_state(
            verifier.clone(),
            require_inventory_provisioner,
        ));

    let app = Router::new()
        .route("/health", get(health))
        .route("/sessions/{id}/seats", get(http::inventory::seats))
        .route("/sessions/{id}/holds", post(http::holds::hold))
        .route("/holds/{id}", get(http::holds::get_hold))
        .route("/orders", post(orders::create))
        .route("/orders/{id}", get(orders::get))
        .merge(internal_routes)
        .fallback(error::route_not_found)
        .method_not_allowed_fallback(error::method_not_allowed)
        // Layers run outside-in from the last one: problems are rendered for timeouts and panics too
        .layer(CatchPanicLayer::custom(error::panic_to_problem))
        .layer(from_fn_with_state(request_timeout, error::enforce_timeout))
        .layer(middleware::from_fn(error::render_problems))
        // Outermost, so preflights are answered before authentication and every response,
        // problem documents included, carries the CORS headers
        .layer(cors::layer_from_env().unwrap_or_else(tower_http::cors::CorsLayer::new))
        .with_state(App { db, verifier });

    let address = SocketAddr::from(([0, 0, 0, 0], port));

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("Could not bind TCP listener");

    println!("Inventory & Orders listening on {address}");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(Into::into)
}

/// Reads a duration in milliseconds from the environment, falling back to [default].
fn env_millis(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .map(|value| {
            value
                .parse()
                .unwrap_or_else(|_| panic!("{name} must be a number of milliseconds"))
        })
        .unwrap_or(default)
}

/// Completes on Ctrl+C or SIGTERM (sent by `docker compose stop`), so in-flight requests can finish
/// and their transactions commit before the process exits (L10).
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("Could not install the Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("Could not install the SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    println!("Shutdown signal received, draining in-flight requests");
}
