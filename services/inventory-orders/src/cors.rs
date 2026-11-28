//! CORS policy for browser clients (the SPA), mirroring Catalogue's `CorsConfig`.
//!
//! Allowed origins come from `CORS_ALLOWED_ORIGINS`, a comma-separated list of origins or patterns
//! with a port wildcard (`http://localhost:*`). An empty value disables CORS, as behind the API gateway
//! the SPA and the API share one origin.

use axum::http::{HeaderName, HeaderValue, Method, header};
use std::time::Duration;
use tower_http::cors::{AllowOrigin, CorsLayer};

const DEFAULT_ALLOWED_ORIGINS: &str = "http://localhost:*,http://127.0.0.1:*";
const DEFAULT_MAX_AGE_SECONDS: u64 = 3600;

/// Builds the CORS layer from the environment, or `None` when no origin is allowed.
pub(crate) fn layer_from_env() -> Option<CorsLayer> {
    let raw = std::env::var("CORS_ALLOWED_ORIGINS")
        .unwrap_or_else(|_| DEFAULT_ALLOWED_ORIGINS.to_owned());
    let patterns: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
        .map(str::to_owned)
        .collect();
    if patterns.is_empty() {
        return None;
    }

    let max_age = std::env::var("CORS_MAX_AGE_SECONDS")
        .ok()
        .map(|value| {
            value
                .parse()
                .expect("CORS_MAX_AGE_SECONDS must be a number of seconds")
        })
        .unwrap_or(DEFAULT_MAX_AGE_SECONDS);

    Some(
        CorsLayer::new()
            .allow_origin(AllowOrigin::predicate(move |origin: &HeaderValue, _| {
                origin
                    .to_str()
                    .is_ok_and(|origin| patterns.iter().any(|p| origin_matches(p, origin)))
            }))
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::DELETE,
                Method::OPTIONS,
            ])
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
            .expose_headers([
                header::ETAG,
                header::LOCATION,
                header::RETRY_AFTER,
                HeaderName::from_static("x-request-id"),
            ])
            // Bearer tokens travel in the Authorization header, not in cookies
            .allow_credentials(false)
            .max_age(Duration::from_secs(max_age)),
    )
}

/// Matches an origin against an exact origin or a pattern ending in `:*` (any numeric port).
fn origin_matches(pattern: &str, origin: &str) -> bool {
    match pattern.strip_suffix(":*") {
        Some(base) => origin
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix(':'))
            .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())),
        None => origin == pattern,
    }
}

#[cfg(test)]
mod tests {
    use super::origin_matches;

    #[test]
    fn port_wildcard_matches_only_numeric_ports_of_the_same_host() {
        assert!(origin_matches(
            "http://localhost:*",
            "http://localhost:3000"
        ));
        assert!(!origin_matches("http://localhost:*", "http://localhost"));
        assert!(!origin_matches(
            "http://localhost:*",
            "http://localhost.evil.com:3000"
        ));
        assert!(!origin_matches(
            "http://localhost:*",
            "https://localhost:3000"
        ));
        assert!(origin_matches(
            "https://app.example.com",
            "https://app.example.com"
        ));
        assert!(!origin_matches(
            "https://app.example.com",
            "https://app.example.com:8443"
        ));
    }
}
