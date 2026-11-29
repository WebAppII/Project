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
pub(crate) fn panic_to_problem(panic: Box<dyn std::any::Any + Send + 'static>) -> Response {
    let message = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("unknown panic");
    tracing::error!(panic_message = %message, "Handler panicked");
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
                tracing::error!(error = ?error, "Database operation failed");
                Self::new(&INTERNAL_ERROR, "An unexpected internal error occurred")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        extract::{DefaultBodyLimit, rejection::JsonRejection},
        http::Request,
        routing::{get, post},
    };
    use serde::Deserialize;
    use serde_json::Value;
    use std::time::Duration;
    use tower::ServiceExt;

    async fn seat_taken() -> Problem {
        Problem::from(ServiceError::SeatAlreadyReserved)
    }

    async fn no_token() -> Problem {
        Problem::new(&UNAUTHORIZED, "Invalid or missing bearer token")
    }

    async fn invalid_token() -> crate::auth::AuthError {
        crate::auth::AuthError::InvalidToken
    }

    async fn wrong_role() -> crate::auth::AuthError {
        crate::auth::AuthError::Forbidden("Missing customer role")
    }

    #[derive(Deserialize)]
    struct RequiredBody {
        value: u8,
    }

    async fn parse_body(
        payload: std::result::Result<Json<RequiredBody>, JsonRejection>,
    ) -> Result<StatusCode> {
        let body = crate::body(payload)?;
        let _value = body.value;
        Ok(StatusCode::NO_CONTENT)
    }

    async fn missing_token() -> crate::auth::AuthError {
        crate::auth::AuthError::MissingToken
    }

    fn app() -> Router {
        Router::new()
            .route("/seat", get(seat_taken))
            .route("/auth", get(no_token))
            .route("/auth/missing", get(missing_token))
            .route("/auth/invalid", get(invalid_token))
            .route("/auth/role", get(wrong_role))
            .route("/parse", post(parse_body))
            .fallback(route_not_found)
            .method_not_allowed_fallback(method_not_allowed)
            .layer(axum::middleware::from_fn(render_problems))
    }

    async fn call(method: &str, path: &str) -> (StatusCode, axum::http::HeaderMap, Value) {
        let response = app()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, headers, serde_json::from_slice(&bytes).unwrap())
    }

    /// A domain conflict carries its own type, title and stable code, not a generic CONFLICT.
    #[tokio::test]
    async fn domain_failure_is_rendered_with_its_own_class() {
        let (status, headers, body) = call("GET", "/seat").await;

        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
        assert_eq!(
            body["type"],
            "https://api.example.com/problems/seat-already-reserved"
        );
        assert_eq!(body["title"], "Seat already reserved");
        assert_eq!(body["status"], 409);
        assert_eq!(body["code"], "seat_already_reserved");
        assert_eq!(body["instance"], "/seat");
    }

    /// Distinct 409 causes are distinguishable by code.
    #[test]
    fn conflicts_have_distinct_codes() {
        let codes = [
            ServiceError::SeatAlreadyReserved,
            ServiceError::CustomerHoldLimitExceeded,
            ServiceError::HoldInProgress,
            ServiceError::HoldInactive,
        ]
        .map(|error| Problem::from(error).class.code);

        assert_eq!(
            codes,
            [
                "seat_already_reserved",
                "customer_hold_limit_exceeded",
                "idempotency_key_in_progress",
                "hold_inactive"
            ]
        );
    }

    /// A 401 includes the Bearer challenge.
    #[tokio::test]
    async fn unauthorized_includes_bearer_challenge() {
        let (status, headers, body) = call("GET", "/auth").await;

        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");
        assert_eq!(body["code"], "unauthorized");
    }

    /// RFC 6750 §3.1: no error code without credentials, invalid_token and insufficient_scope otherwise.
    #[tokio::test]
    async fn auth_failures_carry_rfc6750_challenges() {
        let (status, headers, body) = call("GET", "/auth/missing").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(headers[header::WWW_AUTHENTICATE], "Bearer");
        assert_eq!(body["code"], "unauthorized");

        let (status, headers, body) = call("GET", "/auth/invalid").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let challenge = headers[header::WWW_AUTHENTICATE].to_str().unwrap();
        assert!(
            challenge.starts_with(r#"Bearer error="invalid_token""#),
            "{challenge}"
        );
        assert_eq!(body["code"], "unauthorized");

        let (status, headers, body) = call("GET", "/auth/role").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let challenge = headers[header::WWW_AUTHENTICATE].to_str().unwrap();
        assert!(
            challenge.starts_with(r#"Bearer error="insufficient_scope""#),
            "{challenge}"
        );
        assert_eq!(body["code"], "forbidden");
        assert_eq!(body["detail"], "Missing customer role");
    }

    /// Unknown paths and unsupported methods use the same format.
    #[tokio::test]
    async fn router_fallbacks_are_problem_documents() {
        let (status, _, body) = call("GET", "/missing").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["code"], "not_found");

        let (status, headers, body) = call("POST", "/seat").await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        let allow = headers[header::ALLOW].to_str().unwrap();
        assert!(allow.split(',').any(|method| method.trim() == "GET"));
        assert_eq!(body["code"], "method_not_allowed");
    }

    #[test]
    fn every_service_error_maps_to_its_problem_class() {
        let cases = [
            (ServiceError::InvalidSeatSelection, "validation_failed"),
            (ServiceError::HoldInProgress, "idempotency_key_in_progress"),
            (ServiceError::InventoryNotFound, "inventory_not_found"),
            (ServiceError::HoldKeyReused, "idempotency_key_reused"),
            (ServiceError::SalesClosed, "sales_closed"),
            (ServiceError::SeatAlreadyReserved, "seat_already_reserved"),
            (
                ServiceError::CustomerHoldLimitExceeded,
                "customer_hold_limit_exceeded",
            ),
            (ServiceError::SeatNotFound, "seat_not_found"),
            (ServiceError::OrderInProgress, "idempotency_key_in_progress"),
            (ServiceError::OrderKeyReused, "idempotency_key_reused"),
            (ServiceError::HoldNotFound, "hold_not_found"),
            (ServiceError::HoldInactive, "hold_inactive"),
            (
                ServiceError::from(sqlx::Error::RowNotFound),
                "internal_error",
            ),
            (
                ServiceError::from(sqlx::Error::PoolTimedOut),
                "service_overloaded",
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(Problem::from(error).class.code, expected);
        }
    }

    fn json_app() -> Router {
        Router::new()
            .route("/", post(parse_body))
            .layer(DefaultBodyLimit::max(16))
            .layer(axum::middleware::from_fn(render_problems))
    }

    async fn json_call(content_type: &str, body: &str) -> (StatusCode, Value) {
        let response = json_app()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/")
                    .header(header::CONTENT_TYPE, content_type)
                    .body(Body::from(body.to_owned()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn json_rejections_have_distinct_problem_classes() {
        let (status, body) = json_call("text/plain", r#"{"value":1}"#).await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(body["code"], "unsupported_media_type");

        let (status, body) =
            json_call("application/json", r#"{"value":12345678901234567890}"#).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body["code"], "content_too_large");

        let (status, body) = json_call("application/json", r#"{"other":1}"#).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "malformed_request");

        let (status, body) = json_call("application/json", "{").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], "malformed_request");
    }

    #[test]
    fn panic_payloads_are_redacted_into_internal_errors() {
        for panic in [
            Box::new("string panic") as Box<dyn std::any::Any + Send>,
            Box::new(String::from("owned panic")),
            Box::new(17_u8),
        ] {
            let response = panic_to_problem(panic);
            assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(
                response.extensions().get::<Problem>().unwrap().class.code,
                "internal_error"
            );
        }
    }

    async fn quick() -> &'static str {
        "ok"
    }

    async fn slow() -> &'static str {
        tokio::time::sleep(Duration::from_millis(30)).await;
        "late"
    }

    async fn request_with_timeout(path: &str, budget: Duration) -> StatusCode {
        Router::new()
            .route("/quick", get(quick))
            .route("/slow", get(slow))
            .layer(axum::middleware::from_fn_with_state(
                budget,
                enforce_timeout,
            ))
            .layer(axum::middleware::from_fn(render_problems))
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    #[tokio::test(start_paused = true)]
    async fn timeout_middleware_passes_fast_responses_and_cancels_slow_ones() {
        assert_eq!(
            request_with_timeout("/quick", Duration::from_secs(1)).await,
            StatusCode::OK
        );
        assert_eq!(
            request_with_timeout("/slow", Duration::from_millis(1)).await,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[tokio::test]
    async fn problem_renderer_leaves_success_responses_untouched() {
        let response = Router::new()
            .route("/ok", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(render_problems))
            .oneshot(Request::builder().uri("/ok").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test(start_paused = true)]
    async fn successful_json_body_is_parsed_and_fast_responses_pass_timeouts() {
        let response = app()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/parse")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"value":1}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            request_with_timeout("/slow", Duration::from_secs(1)).await,
            StatusCode::OK
        );
        assert!(response.extensions().get::<Problem>().is_none());
    }
}
