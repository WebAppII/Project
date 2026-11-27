mod auth;

use axum::{
    Json, Router,
    extract::Path,
    http::StatusCode,
    middleware::from_fn_with_state,
    routing::{get, put},
};
use serde_json::json;
use std::net::SocketAddr;

use crate::auth::{JwtVerifier, require_inventory_provisioner};

async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "UP",
        "service": "inventory-orders"
    }))
}

async fn provision_session_inventory(
    Path(session_id): Path<String>,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "type": "about:blank",
            "title": "Inventory provisioning is not implemented",
            "status": StatusCode::NOT_IMPLEMENTED.as_u16(),
            "detail": format!("Inventory provisioning for session {session_id} is pending.")
        })),
    )
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .unwrap_or_else(|_| "8082".to_string())
        .parse()
        .expect("PORT must be a valid port number");

    let verifier = JwtVerifier::from_env()?;
    let internal_routes = Router::new()
        .route(
            "/internal/sessions/{session_id}/inventory",
            put(provision_session_inventory),
        )
        .route_layer(from_fn_with_state(
            verifier.clone(),
            require_inventory_provisioner,
        ));

    let app = Router::new()
        .route("/health", get(health))
        .merge(internal_routes);

    let address = SocketAddr::from(([0, 0, 0, 0], port));

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("Could not bind TCP listener");

    println!("Inventory & Orders listening on {address}");

    axum::serve(listener, app).await.map_err(Into::into)
}
