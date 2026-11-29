//! CORS policy for browser clients (the SPA), mirroring Catalogue's `CorsConfig`.
//!
//! Allowed origins come from the validated configuration (`CORS_ALLOWED_ORIGINS`, see `config.rs`):
//! origins or patterns with a port wildcard (`http://localhost:*`). An empty list disables CORS, as
//! behind the API gateway the SPA and the API share one origin.

use axum::http::{HeaderName, HeaderValue, Method, header};
use tower_http::cors::{AllowOrigin, CorsLayer};

use crate::config::CorsConfig;

/// Builds the CORS layer from the configuration, or `None` when no origin is allowed.
pub(crate) fn layer(config: &CorsConfig) -> Option<CorsLayer> {
    if config.allowed_origins.is_empty() {
        return None;
    }
    let patterns = config.allowed_origins.clone();
    let max_age = config.max_age;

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
            // Let browser code read response headers used by the API client (L13).
            .expose_headers([
                header::ETAG,
                header::LOCATION,
                header::RETRY_AFTER,
                HeaderName::from_static("x-request-id"),
            ])
            // The SPA sends a bearer token in Authorization, so it does not need
            // cross-origin cookies or credentialed requests (L13).
            .allow_credentials(false)
            .max_age(max_age),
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
    use super::{layer, origin_matches};
    use crate::config::CorsConfig;
    use axum::{
        Router,
        body::Body,
        http::{Request, header},
        routing::get,
    };
    use std::time::Duration;
    use tower::ServiceExt;

    #[tokio::test]
    async fn configuration_sets_default_custom_and_disabled_policies() {
        assert!(layer(&CorsConfig::default()).is_some());
        let configured = layer(&CorsConfig {
            allowed_origins: vec!["https://app.example.com".to_owned()],
            max_age: Duration::from_secs(17),
        })
        .unwrap();
        let app = Router::new()
            .route("/", get(|| async { "ok" }))
            .layer(configured);
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("OPTIONS")
                    .uri("/")
                    .header(header::ORIGIN, "https://app.example.com")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            "https://app.example.com"
        );
        assert_eq!(response.headers()[header::ACCESS_CONTROL_MAX_AGE], "17");

        let response = app
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/")
                    .header(header::ORIGIN, "https://app.example.com")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(
            response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            "https://app.example.com"
        );

        assert!(
            layer(&CorsConfig {
                allowed_origins: Vec::new(),
                max_age: Duration::from_secs(17),
            })
            .is_none()
        );
    }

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
