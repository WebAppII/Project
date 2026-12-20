//! Render problem details and handle HTTP failures (L13).

use super::{Problem, classes::*};
use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

const PROBLEM_BASE_URI: &str = "https://api.example.com/problems";

/// Renders attached problems as `application/problem+json`, using the request path as the instance.
pub(crate) async fn render_problems(request: axum::extract::Request, next: Next) -> Response {
    // Read the context before handing ownership of the request to the next layer (L12).
    let context = request
        .extensions()
        .get::<crate::request_id::RequestContext>()
        .cloned();
    let instance = request.uri().path().to_owned();
    let mut response = next.run(request).await;
    let Some(Problem {
        class,
        detail,
        challenge,
        errors,
    }) = response.extensions_mut().remove::<Problem>()
    else {
        return response;
    };

    // Log 503 responses here. Database failures and panics that produce
    // a 500 are logged where their diagnostic context is available (L13).
    if class.status == StatusCode::SERVICE_UNAVAILABLE {
        tracing::error!(
            event = "service_unavailable",
            error_kind = class.code,
            status = class.status.as_u16(),
            "Service unavailable"
        );
    }

    let slug = class.code.replace('_', "-");
    let mut body = json!({
        "type": format!("{PROBLEM_BASE_URI}/{slug}"),
        "title": class.title,
        "status": class.status.as_u16(),
        "detail": detail,
        "instance": instance,
        "code": class.code
    });
    // Keep the request path in instance and expose the correlation ID separately (L13, L25).
    if let Some(context) = context {
        body["requestId"] = json!(context.request_id);
    }
    if !errors.is_empty() {
        body["errors"] = errors
            .iter()
            .map(|error| json!({"field": error.field, "code": error.code, "detail": error.detail}))
            .collect();
    }
    let mut rendered = (
        class.status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(body),
    )
        .into_response();

    // RFC 9110 §15.5.2: every 401 carries a challenge; a bare `Bearer` when none is more specific
    let challenge = challenge.or((class.status == StatusCode::UNAUTHORIZED).then_some("Bearer"));
    if let Some(challenge) = challenge {
        rendered.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static(challenge),
        );
    }
    // Tell clients when to retry after load shedding (L11).
    if class.code == SERVICE_OVERLOADED.code {
        rendered
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
    }
    rendered
}

/// Converts a handler panic into an opaque 500 response (L13).
pub(crate) fn panic_to_problem(_panic: Box<dyn std::any::Any + Send + 'static>) -> Response {
    // Never log a panic payload: it may contain request data (L25).
    tracing::error!(event = "handler_panicked", backtrace = %std::backtrace::Backtrace::force_capture(), "Handler panicked");
    Problem::new(&INTERNAL_ERROR, "An unexpected internal error occurred").into_response()
}

/// Returns a 503 problem when the request exceeds its time budget (L13).
pub(crate) async fn enforce_timeout(
    axum::extract::State(budget): axum::extract::State<std::time::Duration>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    match tokio::time::timeout(budget, next.run(request)).await {
        Ok(response) => response,
        Err(_) => Problem::new(
            &REQUEST_TIMEOUT,
            "The request did not complete within its time budget",
        )
        .into_response(),
    }
}

/// Answers requests to unknown paths with the same problem format.
pub(crate) async fn route_not_found() -> Problem {
    Problem::new(&NOT_FOUND, "No resource matches the request path")
}

/// Answers unsupported methods on known paths with the same problem format.
pub(crate) async fn method_not_allowed() -> Problem {
    Problem::new(
        &METHOD_NOT_ALLOWED,
        "The method is not supported for this resource",
    )
}
