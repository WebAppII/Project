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
mod request_id;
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

use std::sync::Arc;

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
    tracing_subscriber::fmt::init();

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

    // Stop the HTTP server and the cleanup task together (L09).
    let shutdown = tokio_util::sync::CancellationToken::new();
    let cleanup_shutdown = shutdown.clone();
    let server_shutdown = shutdown.clone();
    let pool_to_close = cleanup_db.clone();

    let cleanup = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                biased;
                () = cleanup_shutdown.cancelled() => break,
                _ = interval.tick() => {
                    if let Err(error) =
                        store::purge_expired_idempotency_keys(&cleanup_db).await
                    {
                        tracing::warn!(%error, "Could not purge expired idempotency keys");
                    }
                }
            }
        }
    });

    let server_result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            server_shutdown.cancel();
        })
        .await;

    // Also stop cleanup if the server exits before a signal arrives.
    shutdown.cancel();
    let cleanup_result = cleanup.await;
    pool_to_close.close().await;

    server_result?;
    cleanup_result?;
    Ok(())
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

fn router(app: App, request_timeout: Duration, cors: &CorsConfig) -> Router {
    let verifier = app.verifier.clone();

    let customer_routes = Router::new()
        .route(
            "/sessions/{id}/holds",
            post(http::holds::hold).layer(axum::extract::DefaultBodyLimit::max(
                CUSTOMER_COMMAND_MAX_BYTES,
            )),
        )
        .route("/holds/{id}", get(http::holds::get_hold))
        .route(
            "/orders",
            post(http::orders::create).layer(axum::extract::DefaultBodyLimit::max(
                CUSTOMER_COMMAND_MAX_BYTES,
            )),
        )
        .route("/orders/{id}", get(http::orders::get))
        .route_layer(from_fn_with_state(verifier.clone(), auth::require_customer));

    // Apply the provisioner role check only to the internal inventory route.
    let internal_routes = Router::new()
        .route(
            "/internal/sessions/{session_id}/inventory",
            put(http::inventory::provision_session_inventory).layer(
                axum::extract::DefaultBodyLimit::max(INVENTORY_PROVISIONING_MAX_BYTES),
            ),
        )
        .route_layer(from_fn_with_state(
            verifier.clone(),
            require_inventory_provisioner,
        ));

    Router::new()
        .route("/health", get(health))
        .route("/sessions/{id}/seats", get(http::inventory::seats))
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

    #[tokio::test]
    async fn overloaded_requests_return_503_with_retry_after() {
        use axum::{
            body::{Body, to_bytes},
            http::{Request, StatusCode, header},
        };
        use tower::ServiceExt;

        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
        let occupied = permits.clone().try_acquire_owned().unwrap();

        let app = axum::Router::new()
            .route("/", axum::routing::get(|| async { StatusCode::NO_CONTENT }))
            .layer(axum::middleware::from_fn_with_state(
                permits,
                super::limit_concurrent_requests,
            ))
            .layer(axum::middleware::from_fn(super::error::render_problems));

        let response = app
            .clone()
            .oneshot(Request::new(Body::empty()))
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[header::RETRY_AFTER], "1");
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/problem+json"
        );

        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(problem["code"], "service_overloaded");

        drop(occupied);
        let response = app.oneshot(Request::new(Body::empty())).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn a_handler_panic_is_logged_with_its_request_id() {
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };
        use std::{
            io,
            sync::{Arc, Mutex},
        };
        use tower::ServiceExt;
        use tracing::instrument::WithSubscriber;

        struct LogWriter(Arc<Mutex<Vec<u8>>>);

        impl io::Write for LogWriter {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        async fn failing_handler() -> StatusCode {
            panic!("test handler failure");
        }

        let logs = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&logs);
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || LogWriter(Arc::clone(&output)))
            .finish();

        let app = axum::Router::new()
            .route("/", axum::routing::get(failing_handler))
            .layer(tower_http::catch_panic::CatchPanicLayer::custom(
                super::error::panic_to_problem,
            ))
            .layer(axum::middleware::from_fn(super::error::render_problems))
            .layer(axum::middleware::from_fn(super::request_id::correlate));

        let request = Request::builder()
            .uri("/")
            .header("x-request-id", "l13-test-500")
            .body(Body::empty())
            .unwrap();

        let response = app
            .oneshot(request)
            .with_subscriber(subscriber)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(response.headers()["x-request-id"], "l13-test-500");

        let captured = logs.lock().unwrap();
        let log = String::from_utf8_lossy(&captured);
        assert!(
            log.lines().any(|line| {
                line.contains("ERROR")
                    && line.contains("Handler panicked")
                    && line.contains("l13-test-500")
            }),
            "Expected the panic log to contain the request ID. Logs:\n{log}"
        );
    }
}
