//! Starts Inventory & Orders, applies database migrations, and configures the HTTP routes.

mod auth;
mod config;
#[cfg(test)]
mod contract_tests;
mod cors;
#[cfg(test)]
mod db_tests;
mod domain;
mod error;
mod http;
mod service;
mod store;
#[cfg(test)]
mod test_support;

use axum::{
    Json, Router,
    extract::rejection::JsonRejection,
    http::HeaderMap,
    middleware::{self, from_fn_with_state},
    routing::{get, post, put},
};
use serde_json::json;
use sqlx::PgPool;
#[cfg(not(test))]
use sqlx::postgres::PgPoolOptions;
#[cfg(not(test))]
use std::net::SocketAddr;
use std::time::Duration;
use tower_http::catch_panic::CatchPanicLayer;

use crate::auth::{JwtVerifier, require_inventory_provisioner};
#[cfg(not(test))]
use crate::config::Config;
use crate::config::CorsConfig;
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
fn price(amount: &str, currency: &str) -> Option<u64> {
    if currency != "EUR" {
        return None;
    }
    let (units, cents) = amount.split_once('.')?;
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
#[cfg(not(test))]
#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    // Every environment-dependent value is read and validated here, before anything starts (L06, L10)
    let config = Config::from_env()?;

    let db = PgPoolOptions::new()
        .max_connections(config.database.max_connections)
        .acquire_timeout(config.database.acquire_timeout)
        .connect(&config.database.url)
        .await?;

    // Apply pending schema migrations before accepting HTTP requests (L20).
    sqlx::migrate!().run(&db).await?;

    let verifier = JwtVerifier::new(&config.keycloak)?;

    let cleanup_db = db.clone();

    let app = router(App { db, verifier }, config.request_timeout, &config.cors);

    let address = SocketAddr::from(([0, 0, 0, 0], config.port));

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("Could not bind TCP listener");

    println!("Inventory & Orders listening on {address}");

    let cleanup = async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            interval.tick().await;
            if let Err(error) = store::purge_expired_idempotency_keys(&cleanup_db).await {
                eprintln!("Could not purge expired idempotency keys: {error}");
            }
        }
    };

    // Run periodic cleanup alongside the server and stop it when the server exits (L09).
    tokio::select! {
        result = async {
            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown_signal())
                .await
        } => result.map_err(Into::into),
        () = cleanup => unreachable!("The idempotency cleanup loop does not exit"),
    }
}

fn router(app: App, request_timeout: Duration, cors: &CorsConfig) -> Router {
    let verifier = app.verifier.clone();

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

    Router::new()
        .route("/health", get(health))
        .route("/sessions/{id}/seats", get(http::inventory::seats))
        .route("/sessions/{id}/holds", post(http::holds::hold))
        .route("/holds/{id}", get(http::holds::get_hold))
        .route("/orders", post(http::orders::create))
        .route("/orders/{id}", get(http::orders::get))
        .merge(internal_routes)
        .fallback(error::route_not_found)
        .method_not_allowed_fallback(error::method_not_allowed)
        // Layers run outside-in from the last one: problems are rendered for timeouts and panics too
        .layer(CatchPanicLayer::custom(error::panic_to_problem))
        .layer(from_fn_with_state(request_timeout, error::enforce_timeout))
        .layer(middleware::from_fn(error::render_problems))
        // Outermost, so preflights are answered before authentication and every response,
        // problem documents included, carries the CORS headers
        .layer(cors::layer(cors).unwrap_or_default())
        .with_state(app)
}

/// Completes on Ctrl+C or SIGTERM (sent by `docker compose stop`), so in-flight requests can finish
/// and their transactions commit before the process exits (L10).
#[cfg(not(test))]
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

#[cfg(test)]
mod tests {
    //! Unit tests of the private helpers; the HTTP contract is in contract_tests.rs, the database in db_tests.rs.
    use super::{price, version};
    use axum::http::{HeaderMap, HeaderValue};

    #[test]
    fn parses_eur_prices_to_cents_with_strict_validation() {
        assert_eq!(price("12.34", "EUR"), Some(1234));
        assert_eq!(price("0.00", "EUR"), Some(0));
        assert_eq!(price("1.00", "USD"), None);

        for amount in [
            "1",
            "01.00",
            ".00",
            "1.0",
            "1.000",
            "-1.00",
            "1.a0",
            "18446744073709551616.00",
            "184467440737095516.16",
        ] {
            assert_eq!(price(amount, "EUR"), None, "{amount}");
        }
    }

    #[test]
    fn accepts_only_api_version_one_or_an_omitted_header() {
        assert!(version(&HeaderMap::new()).is_ok());
        let mut supported = HeaderMap::new();
        supported.insert("x-api-version", HeaderValue::from_static("1.0"));
        assert!(version(&supported).is_ok());
        let mut unsupported = HeaderMap::new();
        unsupported.insert("x-api-version", HeaderValue::from_static("2.0"));
        assert!(version(&unsupported).is_err());
    }
}
