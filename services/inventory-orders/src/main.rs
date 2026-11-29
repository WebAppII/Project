//! Starts Inventory & Orders, applies database migrations, and configures the HTTP routes.

mod auth;
#[cfg(test)]
mod contract_tests;
mod cors;
#[cfg(test)]
mod db_tests;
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
use serde_json::{Value, json};
use sqlx::PgPool;
#[cfg(not(test))]
use sqlx::postgres::PgPoolOptions;
#[cfg(not(test))]
use std::net::SocketAddr;
use std::time::Duration;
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
#[cfg(not(test))]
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

    // Apply pending schema migrations before accepting HTTP requests (L20).
    sqlx::migrate!().run(&db).await?;

    let verifier = JwtVerifier::from_env()?;

    let cleanup_db = db.clone();

    let app = router(App { db, verifier }, request_timeout);

    let address = SocketAddr::from(([0, 0, 0, 0], port));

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

fn router(app: App, request_timeout: Duration) -> Router {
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
        .layer(cors::layer_from_env().unwrap_or_else(tower_http::cors::CorsLayer::new))
        .with_state(app)
}

/// Reads a duration in milliseconds from the environment, falling back to [default].
fn env_millis(name: &str, default: u64) -> u64 {
    parse_millis(std::env::var(name).ok(), name, default)
}

fn parse_millis(value: Option<String>, name: &str, default: u64) -> u64 {
    value
        .map(|value| {
            value
                .parse()
                .unwrap_or_else(|_| panic!("{name} must be a number of milliseconds"))
        })
        .unwrap_or(default)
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
    use super::{env_millis, parse_millis, price, version};
    use axum::http::{HeaderMap, HeaderValue};
    use serde_json::json;

    #[test]
    fn parses_eur_prices_to_cents_with_strict_validation() {
        assert_eq!(
            price(&json!({"amount":"12.34","currency":"EUR"})),
            Some(1234)
        );
        assert_eq!(price(&json!({"amount":"0.00","currency":"EUR"})), Some(0));
        assert_eq!(price(&json!({"amount":"1.00","currency":"USD"})), None);
        assert_eq!(price(&json!({"amount":12.00,"currency":"EUR"})), None);
        assert_eq!(price(&json!({"currency":"EUR"})), None);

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
            assert_eq!(
                price(&json!({"amount":amount,"currency":"EUR"})),
                None,
                "{amount}"
            );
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

    #[test]
    fn parses_timeout_milliseconds_with_defaults_and_rejects_invalid_values() {
        assert_eq!(
            env_millis("INVENTORY_ORDERS_TEST_TIMEOUT_NOT_SET_9348", 4000),
            4000
        );
        assert_eq!(parse_millis(Some("25".to_owned()), "TIMEOUT", 4000), 25);
        assert_eq!(parse_millis(None, "TIMEOUT", 4000), 4000);
        assert!(
            std::panic::catch_unwind(|| {
                parse_millis(Some("invalid".to_owned()), "TIMEOUT", 4000)
            })
            .is_err()
        );
    }
}
