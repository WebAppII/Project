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
    layer_from_config(
        std::env::var("CORS_ALLOWED_ORIGINS").ok(),
        std::env::var("CORS_MAX_AGE_SECONDS").ok(),
    )
}

fn layer_from_config(raw: Option<String>, max_age: Option<String>) -> Option<CorsLayer> {
    let raw = raw.unwrap_or_else(|| DEFAULT_ALLOWED_ORIGINS.to_owned());
    let patterns: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
        .map(str::to_owned)
        .collect();
    if patterns.is_empty() {
        return None;
    }

    let max_age = max_age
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
    use super::{layer_from_config, origin_matches};
    use axum::{
        Router,
        body::Body,
        http::{Request, header},
        routing::get,
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn environment_configures_default_custom_and_disabled_policies() {
        assert!(layer_from_config(None, None).is_some());
        let configured = layer_from_config(
            Some(" , https://app.example.com ,, ".to_owned()),
            Some("17".to_owned()),
        )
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

        assert!(layer_from_config(Some(" , , ".to_owned()), None).is_none());
    }

    #[test]
    fn invalid_max_age_is_rejected() {
        assert!(
            std::panic::catch_unwind(|| {
                layer_from_config(
                    Some("https://app.example.com".to_owned()),
                    Some("not-a-number".to_owned()),
                )
            })
            .is_err()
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
