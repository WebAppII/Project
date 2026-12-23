//! Browser CORS policy for Inventory & Orders (L13, L24).
//!
//! A single layer uses exact origins validated at startup.
//! An empty allowlist disables the layer.

use crate::config::CorsConfig;
use axum::http::{HeaderName, HeaderValue, Method, header};
use tower_http::cors::CorsLayer;

/// Builds the policy for browser requests and their preflights (L13).
pub(crate) fn layer(config: &CorsConfig) -> Option<CorsLayer> {
    if config.allowed_origins.is_empty() {
        return None;
    }

    // Configuration validation guarantees canonical ASCII HTTP(S) origins.
    let origins: Vec<HeaderValue> = config
        .allowed_origins
        .iter()
        .map(|origin| {
            HeaderValue::from_str(origin)
                .expect("A validated CORS origin must be a valid HTTP header value")
        })
        .collect();

    Some(
        CorsLayer::new()
            .allow_origin(origins)
            // Tower handles OPTIONS preflights for these methods (L13).
            .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
            .allow_headers([
                header::ACCEPT,
                header::CONTENT_TYPE,
                header::AUTHORIZATION,
                header::IF_MATCH,
                header::IF_NONE_MATCH,
                HeaderName::from_static("x-api-version"),
                HeaderName::from_static("idempotency-key"),
                HeaderName::from_static("x-request-id"),
            ])
            // Let browser code read response headers used by the API client (L13).
            .expose_headers([
                header::ETAG,
                header::LOCATION,
                header::RETRY_AFTER,
                HeaderName::from_static("x-request-id"),
            ])
            // The SPA supplies a bearer token without cross-origin cookies (L24).
            .allow_credentials(false)
            .max_age(config.max_age),
    )
}

#[cfg(test)]
mod tests;
