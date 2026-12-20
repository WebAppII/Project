//! HTTP request correlation for Inventory & Orders (L02, L25).
//!
//! The middleware shares one request ID with handlers and the tracing
//! span, then returns it in the `X-Request-Id` response header (L12, L25).

use axum::Router;
use axum::{
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use std::time::Duration;
use tower_http::{
    request_id::{MakeRequestId, PropagateRequestIdLayer, RequestId, SetRequestIdLayer},
    trace::TraceLayer,
};

// -----------------------------------------------------------------------------
// Request header and context
// -----------------------------------------------------------------------------

static HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Handlers access this request-scoped value through Axum extensions (L10, L12).
#[derive(Clone)]
pub(crate) struct RequestContext {
    pub(crate) request_id: String,
}

// -----------------------------------------------------------------------------
// Correlation ID validation and propagation
// -----------------------------------------------------------------------------

/// A validated request ID that can be reused without copying other headers (L25).
#[derive(Clone)]
pub(crate) struct CorrelationId(HeaderValue);

impl CorrelationId {
    /// Accepts 1 to 128 ASCII letters, digits, hyphens, underscores or dots.
    pub(crate) fn parse(id: &str) -> Option<Self> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return None;
        }

        match HeaderValue::from_str(id) {
            Ok(value) => Some(CorrelationId(value)),
            Err(_) => None,
        }
    }

    /// Replaces all previous `X-Request-Id` values with this ID.
    pub(crate) fn apply(&self, headers: &mut HeaderMap) {
        headers.insert(&HEADER, self.0.clone());
    }
}

// -----------------------------------------------------------------------------
// HTTP middleware
// -----------------------------------------------------------------------------

/// Preserve the existing decimal ID format for generated IDs.
#[derive(Clone)]
struct GenerateId;

impl MakeRequestId for GenerateId {
    fn make_request_id<B>(&mut self, _: &axum::http::Request<B>) -> Option<RequestId> {
        Some(RequestId::new(HeaderValue::from(rand::random::<u64>())))
    }
}

/// Tower generates an ID only when the header is absent.
/// Remove invalid or ambiguous values before SetRequestIdLayer runs.
async fn normalize(mut req: Request, next: Next) -> Response {
    let mut values = req.headers().get_all(&HEADER).iter();

    let valid = match (values.next(), values.next()) {
        (Some(value), None) => value
            .to_str()
            .ok()
            .and_then(|raw| CorrelationId::parse(raw.trim())),
        _ => None,
    };

    req.extensions_mut().remove::<RequestId>();

    if let Some(id) = valid {
        id.apply(req.headers_mut());
    } else {
        req.headers_mut().remove(&HEADER);
    }

    next.run(req).await
}

/// Share the validated ID with handlers and problem rendering (L12).
async fn context(mut req: Request, next: Next) -> Response {
    let request_id = String::from_utf8_lossy(req.headers()[&HEADER].as_bytes()).into_owned();

    req.extensions_mut().insert(RequestContext { request_id });

    // PropagateRequestIdLayer preserves existing response headers.
    // Remove any conflicting ID so the original request ID always wins.
    let mut response = next.run(req).await;

    response.headers_mut().remove(&HEADER);

    response
}

/// Axum runs the last layer first. Establish correlation before tracing,
/// authentication and timeouts (L02, L25).
pub(crate) fn with_correlation(router: Router) -> Router {
    let trace = TraceLayer::new_for_http()
        .make_span_with(|req: &Request| {
            let id = String::from_utf8_lossy(req.headers()[&HEADER].as_bytes());

            tracing::info_span!(
                target: "inventory_orders::context",
                "http_request",
                request_id = %id,
                method = %req.method()
            )
        })
        .on_request(())
        .on_failure(())
        .on_response(|res: &Response, elapsed: Duration, _: &tracing::Span| {
            tracing::info!(
                event = "request_completed",
                elapsed_ms = elapsed.as_millis() as u64,
                status = res.status().as_u16(),
                "Request completed"
            );
        });

    router
        .layer(axum::middleware::from_fn(context))
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(trace)
        .layer(SetRequestIdLayer::x_request_id(GenerateId))
        .layer(axum::middleware::from_fn(normalize))
}

#[cfg(test)]
mod tests;
