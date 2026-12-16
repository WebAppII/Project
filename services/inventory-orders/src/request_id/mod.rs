//! HTTP correlation for Inventory & Orders (L02, L10, L12, L25).

use axum::{
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use tracing::Instrument;

static HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Typed metadata shared with handlers through Axum extensions (L12, slide 51).
#[derive(Clone)]
pub(crate) struct RequestContext {
    pub(crate) request_id: String,
}

/// A validated ID can be restored from durable work and applied to each attempt
/// without copying client credentials or other inbound headers (L12, L25).
#[derive(Clone)]
pub(crate) struct CorrelationId(HeaderValue);

impl CorrelationId {
    pub(crate) fn parse(id: &str) -> Option<Self> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return None;
        }
        HeaderValue::from_str(id).ok().map(Self)
    }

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

    /// Replace any previous value so the next hop sees exactly one ID.
    pub(crate) fn apply(&self, headers: &mut HeaderMap) {
        headers.insert(&HEADER, self.0.clone());
    }
}

/// Establish correlation before tracing, authentication and timeouts (L02, slides 25-26).
pub(crate) async fn correlate(mut request: Request, next: Next) -> Response {
    let id = CorrelationId::from_request(request.headers());
    let request_id = String::from_utf8_lossy(id.0.as_bytes()).into_owned();
    id.apply(request.headers_mut());
    let span = tracing::info_span!(target: "inventory_orders::context", "http_request", request_id = %request_id, method = %request.method());
    request
        .extensions_mut()
        .insert(RequestContext { request_id });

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

#[cfg(test)]
mod tests;
