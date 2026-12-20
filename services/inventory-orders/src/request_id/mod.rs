//! HTTP request correlation for Inventory & Orders (L02, L25).
//!
//! The middleware shares one request ID with handlers and the tracing
//! span, then returns it in the `X-Request-Id` response header (L12, L25).

use axum::{
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use tracing::Instrument;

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

    /// Reuses a single valid header value and generates a new ID otherwise.
    fn from_request(headers: &HeaderMap) -> Self {
        let mut values = headers.get_all(&HEADER).iter();

        if let Some(value) = values.next()
            && values.next().is_none()
            && let Ok(raw) = value.to_str()
            && let Some(id) = Self::parse(raw.trim())
        {
            return id;
        }

        Self(HeaderValue::from(rand::random::<u64>()))
    }

    /// Replaces all previous `X-Request-Id` values with this ID.
    pub(crate) fn apply(&self, headers: &mut HeaderMap) {
        headers.insert(&HEADER, self.0.clone());
    }
}

// -----------------------------------------------------------------------------
// HTTP middleware
// -----------------------------------------------------------------------------

/// Establishes the request ID before tracing, authentication and timeouts (L02).
pub(crate) async fn correlate(mut request: Request, next: Next) -> Response {
    let id = CorrelationId::from_request(request.headers());
    let request_id = String::from_utf8_lossy(id.0.as_bytes()).into_owned();

    id.apply(request.headers_mut());

    // The logging filter keeps this target enabled even at WARN or ERROR.
    let span = tracing::info_span!(
        target: "inventory_orders::context",
        "http_request",
        request_id = %request_id,
        method = %request.method()
    );

    request
        .extensions_mut()
        .insert(RequestContext { request_id });

    // Run the remaining middleware and handler inside the request span (L25).
    async move {
        let started = std::time::Instant::now();

        let mut response = next.run(request).await;

        id.apply(response.headers_mut());

        tracing::info!(
            event = "request_completed",
            elapsed_ms = started.elapsed().as_millis() as u64,
            status = response.status().as_u16(),
            "Request completed"
        );

        response
    }
    .instrument(span)
    .await
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

#[cfg(test)]
mod tests;
