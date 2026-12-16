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

fn accepted_id(headers: &HeaderMap) -> Option<&str> {
    let mut values = headers.get_all(&HEADER).iter();
    let id = values.next()?.to_str().ok()?.trim();
    if values.next().is_some() || id.is_empty() || id.len() > 128 {
        return None;
    }
    id.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        .then_some(id)
}

/// Establish correlation before tracing, authentication and timeouts (L02, slides 25-26).
pub(crate) async fn correlate(mut request: Request, next: Next) -> Response {
    let (request_id, value) = accepted_id(request.headers())
        .and_then(|id| {
            HeaderValue::from_str(id)
                .ok()
                .map(|value| (id.to_owned(), value))
        })
        .unwrap_or_else(|| {
            let id = rand::random::<u64>();
            (id.to_string(), HeaderValue::from(id))
        });

    // Keep the header, typed context and log span consistent (L25, slides 13-14).
    request.headers_mut().insert(&HEADER, value.clone());
    let span = tracing::info_span!(target: "inventory_orders::context", "http_request", request_id = %request_id, method = %request.method());
    request
        .extensions_mut()
        .insert(RequestContext { request_id });

    async move {
        let started = std::time::Instant::now();
        let mut response = next.run(request).await;
        response.headers_mut().insert(&HEADER, value);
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
