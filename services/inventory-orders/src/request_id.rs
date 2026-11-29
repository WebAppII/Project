use axum::{
    extract::Request,
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use tracing::Instrument;

static HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Reuses or generates an X-Request-Id and includes it in logs and in the response (L02).
pub(crate) async fn correlate(mut request: Request, next: Next) -> Response {
    // Reuse a valid request ID or generate one without panicking (L08).
    let value = request
        .headers()
        .get(&HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
        .and_then(|value| HeaderValue::from_str(value).ok())
        .unwrap_or_else(|| HeaderValue::from(rand::random::<u64>()));
    request.headers_mut().insert(&HEADER, value.clone());

    let span = tracing::info_span!("http_request", request_id = ?value, method = %request.method());

    async move {
        let mut response = next.run(request).await;
        response.headers_mut().insert(&HEADER, value);
        tracing::info!(status = response.status().as_u16(), "Request completed");
        response
    }
    .instrument(span)
    .await
}
