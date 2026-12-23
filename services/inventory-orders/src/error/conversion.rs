//! Map extraction and service failures to the shared HTTP contract (L13).

use super::{Problem, classes::*};
use crate::service::{FieldViolation, ServiceError};
use axum::{extract::rejection::JsonRejection, http::StatusCode};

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
            // This API uses 400 for binding failures and reserves 422
            // for validation after successful binding (L12, L16).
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
            OrderNotFound => Self::new(&ORDER_NOT_FOUND, "Order not found"),
            CancellationInProgress => Self::new(
                &IDEMPOTENCY_KEY_IN_PROGRESS,
                "Cancellation request still in progress",
            ),
            CancellationKeyReused => Self::new(
                &IDEMPOTENCY_KEY_REUSED,
                "Key reused with different cancellation data",
            ),
            CancellationAlreadyRequested => Self::new(
                &CANCELLATION_ALREADY_REQUESTED,
                "A cancellation already exists for this order",
            ),
            CancellationDeadlinePassed => Self::new(
                &CANCELLATION_DEADLINE_PASSED,
                "Cancellation must be requested at least 24 hours before the session starts",
            ),
            OrderNotCancellable => Self::new(
                &ORDER_NOT_CANCELLABLE,
                "The order cannot be cancelled in its current state",
            ),
            TicketingUnavailable => Self::new(
                &TICKETING_UNAVAILABLE,
                "Ticketing could not confirm cancellation eligibility",
            ),
            TicketAlreadyUsed => Self::new(
                &TICKET_ALREADY_USED,
                "At least one ticket belonging to this order has already been used",
            ),
            HoldNotFound => Self::new(&HOLD_NOT_FOUND, "Hold not found"),
            HoldInactive => Self::new(&HOLD_INACTIVE, "Hold is no longer active"),
            PreconditionFailed => Self::new(
                &PRECONDITION_FAILED,
                "The supplied ETag does not match the current resource version",
            ),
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
