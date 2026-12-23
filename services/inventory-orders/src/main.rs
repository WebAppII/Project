//! Entry point for the Inventory & Orders service.
//!
//! Loads and validates configuration, initializes logging, connects to
//! PostgreSQL, applies pending migrations, and starts the Axum HTTP server.
//!
//! Coordinates graceful shutdown of the HTTP server and background
//! cleanup task before closing the database connection pool (L09, L10).

// -----------------------------------------------------------------------------
// Modules
// -----------------------------------------------------------------------------

mod auth;
mod cancellations;
mod cleanup;
mod config;
mod cors;
mod domain;
mod error;
mod holds;
mod http;
mod inventory;
mod logging;
mod orders;
mod request_id;
mod router;
mod sales;
mod service;
mod state;
mod store;
#[cfg(test)]
mod test_support;

// -----------------------------------------------------------------------------
// Imports
// -----------------------------------------------------------------------------

#[cfg(not(test))]
use crate::{auth::JwtVerifier, config::Config, router::router, state::App};
#[cfg(not(test))]
use sqlx::postgres::PgPoolOptions;
#[cfg(not(test))]
use std::net::SocketAddr;

// -----------------------------------------------------------------------------
// Application startup and graceful shutdown
// -----------------------------------------------------------------------------

/// Initializes the application, starts the Axum server, and coordinates
/// graceful shutdown (L09, L10).
#[cfg(not(test))]
#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    // Load and validate configuration at startup to fail fast (L06, L10).
    let config = Config::from_env()?;

    // Initialize structured logging before starting application services (L25).
    logging::init(config.log_format, config.log_filter)?;

    // Configure pool capacity, acquisition timeout and connection lifetime (L17).
    let db = PgPoolOptions::new()
        .max_connections(config.database.max_connections)
        .acquire_timeout(config.database.acquire_timeout)
        .max_lifetime(config.database.max_lifetime)
        .connect(&config.database.url)
        .await?;

    // Apply pending schema migrations before accepting HTTP requests (L20).
    sqlx::migrate!().run(&db).await?;

    let verifier = JwtVerifier::new(&config.keycloak)?;

    // Clone the pool handle so handlers share the pool that main closes at shutdown (L08, L10).
    let leases = match std::env::var("HOLD_REDIS_URL") {
        Ok(url) => Some(
            tokio::time::timeout(
                std::time::Duration::from_secs(5),
                holds::leases::Leases::connect(&url),
            )
            .await??,
        ),
        Err(std::env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let state = App {
        leases: leases.clone(),
        db: db.clone(),
        verifier,
    };

    let app = router(state, config.request_timeout, &config.cors);

    // Bind the TCP listener before serving HTTP requests (L10).
    let address = SocketAddr::from(([0, 0, 0, 0], config.port));
    let listener = tokio::net::TcpListener::bind(address).await?;

    tracing::info!(
        event = "server_started",
        port = address.port(),
        "Inventory & Orders listening"
    );

    // Coordinate graceful shutdown through a shared cancellation token (L09).
    let shutdown = tokio_util::sync::CancellationToken::new();
    let server_shutdown = shutdown.clone();

    let sync = leases.map(|r| tokio::spawn(r.run(db.clone(), shutdown.clone())));
    let cleanup = cleanup::spawn(db.clone(), shutdown.clone());

    let mut server = axum::serve(listener, app)
        .with_graceful_shutdown(server_shutdown.cancelled_owned())
        .into_future();

    let mut signal_result = Ok(());

    // Start shutdown if a signal arrives or signal handling fails (L09, L10).
    let server_result = tokio::select! {
        result = shutdown_signal() => {
            signal_result = result;

            tracing::info!(
                event = "shutdown_started",
                "Draining in-flight requests"
            );

            shutdown.cancel();
            server.await
        }
        result = &mut server => result,
    };

    // Stop cleanup even if the server exits before a termination signal arrives.
    shutdown.cancel();

    // Wait for cleanup to finish before closing the connection pool (L09).
    let cleanup_result = cleanup.await;
    let sync_result = if let Some(task) = sync {
        task.await
    } else {
        Ok(())
    };
    db.close().await;

    // Propagate errors after releasing application resources (L08, L09).
    signal_result?;
    server_result?;
    cleanup_result?;
    sync_result?;
    Ok(())
}

// -----------------------------------------------------------------------------
// Shutdown signals
// -----------------------------------------------------------------------------

/// Waits for Ctrl+C or, on Unix, SIGTERM and propagates signal handling
/// errors to the caller (L08, L09, L10).
#[cfg(not(test))]
async fn shutdown_signal() -> std::io::Result<()> {
    // Docker Compose normally sends SIGTERM when stopping a container (L10).
    #[cfg(unix)]
    let terminate = async {
        let mut signal = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

        signal
            .recv()
            .await
            .ok_or_else(|| std::io::Error::other("SIGTERM stream closed"))
    };

    // Keep the SIGTERM branch pending on non-Unix platforms.
    #[cfg(not(unix))]
    let terminate = std::future::pending::<std::io::Result<()>>();

    tokio::select! {
        result = tokio::signal::ctrl_c() => result,
        result = terminate => result,
    }
}
