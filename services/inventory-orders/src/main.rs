//! Starts Inventory & Orders, applies database migrations, and configures the HTTP routes.

mod auth;
mod cleanup;
mod config;
mod cors;
mod domain;
mod error;
mod holds;
mod inventory;
mod logging;
mod orders;
mod request_id;
mod router;
mod service;
mod store;
#[cfg(test)]
mod test_support;

use crate::auth::JwtVerifier;
#[cfg(not(test))]
use crate::config::Config;
use crate::error::{Problem, Result};
use axum::{Json, extract::rejection::JsonRejection, http::HeaderMap};
use router::router;
use sqlx::PgPool;
#[cfg(not(test))]
use sqlx::postgres::PgPoolOptions;
#[cfg(not(test))]
use std::net::SocketAddr;
#[cfg(not(test))]
use std::time::Duration;

#[derive(Clone)]
struct App {
    db: PgPool,
    verifier: JwtVerifier,
}

/// Validates the X-API-Version header (L11, ADR-006).
/// Version 1.0 is the default when the header is omitted.
/// Unsupported versions return 400 Bad Request.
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

/// Connects to PostgreSQL, applies migrations, and starts the Axum server.
#[cfg(not(test))]
#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    // Every environment-dependent value is read and validated here, before anything starts (L06, L10)
    let config = Config::from_env()?;
    logging::init(config.log_format, config.log_filter)?;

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

    tracing::info!(
        event = "server_started",
        port = address.port(),
        "Inventory & Orders listening"
    );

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
                    cleanup::run_once(&cleanup_db).await;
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
    tracing::info!(event = "shutdown_started", "Draining in-flight requests");
}
