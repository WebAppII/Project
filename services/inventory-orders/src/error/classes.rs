//! Stable problem types, titles and status codes (L13).

use axum::http::StatusCode;

/// A failure class: its status, title and stable code. The `type` URI is derived from the code.
#[derive(Debug)]
pub(crate) struct ProblemClass {
    pub(super) status: StatusCode,
    pub(super) title: &'static str,
    pub(super) code: &'static str,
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
    CANCELLATION_NOT_FOUND = (NOT_FOUND, "Cancellation not found", "cancellation_not_found");
    // 405: the path exists but does not support this method
    METHOD_NOT_ALLOWED = (METHOD_NOT_ALLOWED, "Method not allowed", "method_not_allowed");
    // 409: contention with the current state
    SEAT_ALREADY_RESERVED = (CONFLICT, "Seat already reserved", "seat_already_reserved");
    CUSTOMER_HOLD_LIMIT_EXCEEDED = (CONFLICT, "Customer hold limit exceeded", "customer_hold_limit_exceeded");
    HOLD_INACTIVE = (CONFLICT, "Hold no longer active", "hold_inactive");
    CANCELLATION_ALREADY_REQUESTED = (CONFLICT, "Cancellation already requested", "cancellation_already_requested");
    CANCELLATION_DEADLINE_PASSED = (CONFLICT, "Cancellation deadline passed", "cancellation_deadline_passed");
    ORDER_NOT_CANCELLABLE = (CONFLICT, "Order cannot be cancelled", "order_not_cancellable");
    TICKET_ALREADY_USED = (CONFLICT, "Ticket already used", "ticket_already_used");
    IDEMPOTENCY_KEY_IN_PROGRESS = (CONFLICT, "Request in progress", "idempotency_key_in_progress");
    INVENTORY_CONFIGURATION_CONFLICT = (CONFLICT, "Inventory configuration conflict", "inventory_configuration_conflict");
    // 412: the supplied ETag does not match the current version (L11, L19).
    PRECONDITION_FAILED = (PRECONDITION_FAILED, "Precondition failed", "precondition_failed");
    PRECONDITION_REQUIRED = (PRECONDITION_REQUIRED, "Precondition required", "precondition_required");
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
    TICKETING_UNAVAILABLE = (SERVICE_UNAVAILABLE, "Ticketing unavailable", "ticketing_unavailable");
    SERVICE_OVERLOADED = (SERVICE_UNAVAILABLE, "Service overloaded", "service_overloaded");
    IDENTITY_PROVIDER_UNAVAILABLE = (SERVICE_UNAVAILABLE, "Identity provider unavailable", "identity_provider_unavailable");
}
