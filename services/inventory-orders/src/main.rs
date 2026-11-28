//! Starts Inventory & Orders, applies database migrations, and configures the HTTP routes.

mod auth;
mod error;
mod http;
mod orders;
mod service;
mod store;

use axum::{
    Json, Router,
    extract::rejection::JsonRejection,
    http::{HeaderMap, StatusCode},
    middleware::{self, Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::net::SocketAddr;

use crate::auth::{JwtVerifier, require_inventory_provisioner};

#[derive(Clone)]
struct App {
    db: PgPool,
    verifier: JwtVerifier,
}

#[derive(Clone, Debug)]
struct Problem(StatusCode, &'static str);

type Result<T> = std::result::Result<T, Problem>;

impl IntoResponse for Problem {
    /// Attaches the problem to the response so the middleware can render it as JSON.
    fn into_response(self) -> Response {
        let mut response = self.0.into_response();
        response.extensions_mut().insert(self);
        response
    }
}

/// Renders attached errors as Problem Details using the request path as the instance.
async fn render_problems(request: axum::extract::Request, next: Next) -> Response {
    let instance = request.uri().path().to_owned();
    let mut response = next.run(request).await;
    if let Some(problem) = response.extensions_mut().remove::<Problem>() {
        let title = problem.0.canonical_reason().unwrap_or("Request failed");
        let code = title.to_ascii_uppercase().replace([' ', '-'], "_");
        return (
            problem.0,
            [("content-type", "application/problem+json")],
            Json(json!({
                "type": "about:blank",
                "title": title,
                "status": problem.0.as_u16(),
                "code": code,
                "instance": instance,
                "detail": problem.1
            })),
        )
            .into_response();
    }
    response
}

impl From<sqlx::Error> for Problem {
    /// Logs the database error and returns a generic internal server error to the client.
    fn from(error: sqlx::Error) -> Self {
        eprintln!("Database operation failed: {error}");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Database operation failed",
        )
    }
}

/// Accepts API version 1.0 or an omitted version header.
fn version(headers: &HeaderMap) -> Result<()> {
    if headers
        .get("x-api-version")
        .is_some_and(|value| value != "1.0")
    {
        return Err(Problem(StatusCode::BAD_REQUEST, "Unsupported API version"));
    }
    Ok(())
}

/// Extracts the parsed JSON body and converts Axum rejections into API errors.
fn body<T>(payload: std::result::Result<Json<T>, JsonRejection>) -> Result<T> {
    payload
        .map(|Json(value)| value)
        .map_err(|error| Problem(error.status(), "Invalid JSON request"))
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
    let db = PgPoolOptions::new()
        .max_connections(12)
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
        .layer(middleware::from_fn(render_problems))
        .with_state(App { db, verifier });

    let address = SocketAddr::from(([0, 0, 0, 0], port));

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("Could not bind TCP listener");

    println!("Inventory & Orders listening on {address}");

    axum::serve(listener, app).await.map_err(Into::into)
}
