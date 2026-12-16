//! The single place where failures become RFC 9457 problem documents (L13).
//!
//! Each failure class has its own `type` URI, `title` and stable `code`, following the same
//! conventions as Catalogue: `https://api.example.com/problems/<slug>` and a snake_case code.
//! Handlers only report a [`Problem`]; the [`render_problems`] middleware serialises it.

use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::service::{FieldViolation, ServiceError};

const PROBLEM_BASE_URI: &str = "https://api.example.com/problems";

/// A failure class: its status, title and stable code. The `type` URI is derived from the code.
#[derive(Debug)]
pub(crate) struct ProblemClass {
    status: StatusCode,
    title: &'static str,
    code: &'static str,
}

macro_rules! problem_classes {
    ($($name:ident = ($status:ident, $title:literal, $code:literal);)*) => {
        $(pub(crate) const $name: ProblemClass = ProblemClass {
            status: StatusCode::$status,
            title: $title,
            code: $code,
        };)*
    };
}

problem_classes! {
    // 400: the request cannot be read or uses unsupported protocol options
    UNSUPPORTED_API_VERSION = (BAD_REQUEST, "Unsupported API version", "unsupported_api_version");
    MALFORMED_REQUEST = (BAD_REQUEST, "Malformed request", "malformed_request");
    INVALID_PARAMETER = (BAD_REQUEST, "Invalid request parameter", "invalid_parameter");
    INVALID_IDEMPOTENCY_KEY = (BAD_REQUEST, "Invalid Idempotency-Key", "invalid_idempotency_key");
    // 401 / 403: identity and permissions
    UNAUTHORIZED = (UNAUTHORIZED, "Authentication required", "unauthorized");
    FORBIDDEN = (FORBIDDEN, "Forbidden", "forbidden");
    // 404: the addressed resource does not exist or is not visible to the caller
    NOT_FOUND = (NOT_FOUND, "Not found", "not_found");
    INVENTORY_NOT_FOUND = (NOT_FOUND, "Inventory not found", "inventory_not_found");
    SEAT_NOT_FOUND = (NOT_FOUND, "Seat not found", "seat_not_found");
    HOLD_NOT_FOUND = (NOT_FOUND, "Hold not found", "hold_not_found");
    ORDER_NOT_FOUND = (NOT_FOUND, "Order not found", "order_not_found");
    METHOD_NOT_ALLOWED = (METHOD_NOT_ALLOWED, "Method not allowed", "method_not_allowed");
    // 409: contention with the current state
    SEAT_ALREADY_RESERVED = (CONFLICT, "Seat already reserved", "seat_already_reserved");
    CUSTOMER_HOLD_LIMIT_EXCEEDED = (CONFLICT, "Customer hold limit exceeded", "customer_hold_limit_exceeded");
    HOLD_INACTIVE = (CONFLICT, "Hold no longer active", "hold_inactive");
    IDEMPOTENCY_KEY_IN_PROGRESS = (CONFLICT, "Request in progress", "idempotency_key_in_progress");
    INVENTORY_CONFIGURATION_CONFLICT = (CONFLICT, "Inventory configuration conflict", "inventory_configuration_conflict");
    // 410: the sales window of the session is not open
    SALES_CLOSED = (GONE, "Sales closed", "sales_closed");
    // 413 / 415: body limits and media type
    CONTENT_TOO_LARGE = (PAYLOAD_TOO_LARGE, "Content too large", "content_too_large");
    UNSUPPORTED_MEDIA_TYPE = (UNSUPPORTED_MEDIA_TYPE, "Unsupported media type", "unsupported_media_type");
    // 422: well-formed request that breaks a validation rule
    VALIDATION_FAILED = (UNPROCESSABLE_ENTITY, "Validation failed", "validation_failed");
    IDEMPOTENCY_KEY_REUSED = (UNPROCESSABLE_ENTITY, "Idempotency-Key reused", "idempotency_key_reused");
    // 5xx: our failures and unavailable dependencies
    INTERNAL_ERROR = (INTERNAL_SERVER_ERROR, "Internal server error", "internal_error");
    REQUEST_TIMEOUT = (SERVICE_UNAVAILABLE, "Request timed out", "request_timeout");
    SERVICE_OVERLOADED = (SERVICE_UNAVAILABLE, "Service overloaded", "service_overloaded");
    IDENTITY_PROVIDER_UNAVAILABLE = (SERVICE_UNAVAILABLE, "Identity provider unavailable", "identity_provider_unavailable");
}

/// A failure reported by a handler: its class, a human-readable detail for this occurrence,
/// for authentication failures the `WWW-Authenticate` challenge (RFC 6750 §3), and for invalid
/// input one entry per broken rule, rendered as the `errors` member (L13, L16).
#[derive(Clone, Debug)]
pub(crate) struct Problem {
    class: &'static ProblemClass,
    detail: &'static str,
    challenge: Option<&'static str>,
    errors: Vec<FieldViolation>,
}

impl Problem {
    pub(crate) const fn new(class: &'static ProblemClass, detail: &'static str) -> Self {
        Self {
            class,
            detail,
            challenge: None,
            errors: Vec::new(),
        }
    }

    /// Sets the `WWW-Authenticate` value sent with this problem.
    pub(crate) fn with_challenge(mut self, challenge: &'static str) -> Self {
        self.challenge = Some(challenge);
        self
    }

    /// Lists the fields that broke a rule; they are rendered sorted by field.
    pub(crate) fn with_errors(mut self, mut errors: Vec<FieldViolation>) -> Self {
        errors.sort_by(|a, b| a.field.cmp(&b.field));
        self.errors = errors;
        self
    }
}

pub(crate) type Result<T> = std::result::Result<T, Problem>;

impl IntoResponse for Problem {
    /// Attaches the problem to the response so [`render_problems`] can add the request path as `instance`.
    fn into_response(self) -> Response {
        let mut response = self.class.status.into_response();
        response.extensions_mut().insert(self);
        response
    }
}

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

/// Turns a panic in a handler into an opaque 500 problem document (L13: `CatchPanicLayer`),
/// so the process keeps serving and the client only learns the failure class.
pub(crate) fn panic_to_problem(_panic: Box<dyn std::any::Any + Send + 'static>) -> Response {
    // Never log a panic payload: it may contain request data (L25, slides 8-9).
    tracing::error!(event = "handler_panicked", backtrace = %std::backtrace::Backtrace::force_capture(), "Handler panicked");
    Problem::new(&INTERNAL_ERROR, "An unexpected internal error occurred").into_response()
}

/// Bounds the time spent on a request (L13: timeout budgets). A request still running when the
/// deadline expires is cancelled and answered with a 503 problem document.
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

impl From<JsonRejection> for Problem {
    /// Classifies body extraction failures by the status Axum assigns to them.
    fn from(rejection: JsonRejection) -> Self {
        match rejection.status() {
            StatusCode::UNSUPPORTED_MEDIA_TYPE => Self::new(
                &UNSUPPORTED_MEDIA_TYPE,
                "Content-Type must be application/json",
            ),
            StatusCode::PAYLOAD_TOO_LARGE => {
                Self::new(&CONTENT_TOO_LARGE, "Request body is too large")
            }
            // Axum answers 422 when the JSON is readable but does not fit the request type (unknown or
            // missing field, wrong type): the body cannot be read as the request, so it is a 400 (L12),
            // as in Catalogue. A 422 is kept for values that break a rule once the body has been read.
            StatusCode::UNPROCESSABLE_ENTITY => Self::new(
                &MALFORMED_REQUEST,
                "Request body does not match the expected schema",
            ),
            _ => Self::new(&MALFORMED_REQUEST, "Request body is not valid JSON"),
        }
    }
}

impl From<ServiceError> for Problem {
    /// Converts a service error into its problem class and detail.
    fn from(error: ServiceError) -> Self {
        use ServiceError::*;

        match error {
            InvalidSeatSelection => Self::new(&VALIDATION_FAILED, "Supply 1 to 10 distinct seats")
                .with_errors(vec![FieldViolation::new(
                    "seatIds",
                    "invalid_value",
                    "must contain 1 to 10 distinct, non-empty seat IDs",
                )]),
            HoldInProgress => Self::new(
                &IDEMPOTENCY_KEY_IN_PROGRESS,
                "Hold request still in progress",
            ),
            InventoryNotFound => Self::new(&INVENTORY_NOT_FOUND, "Inventory not found"),
            HoldKeyReused => Self::new(&IDEMPOTENCY_KEY_REUSED, "Key reused with different seats"),
            SalesClosed => Self::new(&SALES_CLOSED, "Sales window is closed"),
            SeatAlreadyReserved => Self::new(
                &SEAT_ALREADY_RESERVED,
                "At least one seat is already reserved",
            ),
            CustomerHoldLimitExceeded => Self::new(
                &CUSTOMER_HOLD_LIMIT_EXCEEDED,
                "Active holds would exceed 10 seats for this session",
            ),
            SeatNotFound => Self::new(&SEAT_NOT_FOUND, "Seat not found"),
            OrderInProgress => Self::new(
                &IDEMPOTENCY_KEY_IN_PROGRESS,
                "Order request still in progress",
            ),
            OrderKeyReused => {
                Self::new(&IDEMPOTENCY_KEY_REUSED, "Key reused with a different hold")
            }
            HoldNotFound => Self::new(&HOLD_NOT_FOUND, "Hold not found"),
            HoldInactive => Self::new(&HOLD_INACTIVE, "Hold is no longer active"),
            DatabasePoolTimedOut => Self::new(
                &SERVICE_OVERLOADED,
                "Timed out waiting for a database connection",
            ),
            Database(error) => {
                let kind = if error.is::<sqlx::Error>() {
                    "sqlx"
                } else {
                    "stored_data"
                };
                tracing::error!(
                    event = "database_failed",
                    error_kind = kind,
                    "Database operation failed"
                );
                Self::new(&INTERNAL_ERROR, "An unexpected internal error occurred")
            }
        }
    }
}

#[cfg(test)]
mod tests;
