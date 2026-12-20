//! Shared handlers and router for in-process HTTP requests (L21).

use crate::{error::*, service::ServiceError};
use axum::{
    Json, Router,
    body::Body,
    extract::rejection::JsonRejection,
    http::{Request, StatusCode},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::Value;
use tower::ServiceExt;

async fn seat_taken() -> Problem {
    Problem::from(ServiceError::SeatAlreadyReserved)
}

async fn no_token() -> Problem {
    Problem::new(&UNAUTHORIZED, "Invalid or missing bearer token")
}

async fn invalid_token() -> crate::auth::AuthError {
    crate::auth::AuthError::InvalidToken
}

async fn wrong_role() -> crate::auth::AuthError {
    crate::auth::AuthError::Forbidden("Missing customer role")
}

#[derive(Deserialize)]
pub(super) struct RequiredBody {
    value: u8,
}

pub(super) async fn parse_body(
    payload: std::result::Result<Json<RequiredBody>, JsonRejection>,
) -> Result<StatusCode> {
    let body = crate::http::extract::body(payload)?;
    let _value = body.value;
    Ok(StatusCode::NO_CONTENT)
}

async fn missing_token() -> crate::auth::AuthError {
    crate::auth::AuthError::MissingToken
}

pub(super) fn app() -> Router {
    Router::new()
        .route("/seat", get(seat_taken))
        .route("/auth", get(no_token))
        .route("/auth/missing", get(missing_token))
        .route("/auth/invalid", get(invalid_token))
        .route("/auth/role", get(wrong_role))
        .route("/parse", post(parse_body))
        .fallback(route_not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(axum::middleware::from_fn(render_problems))
}

pub(super) async fn call(method: &str, path: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
    let response = app()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, serde_json::from_slice(&bytes).unwrap())
}
