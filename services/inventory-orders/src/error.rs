//! Maps application errors to HTTP problem responses.

use axum::http::StatusCode;

use crate::{Problem, service::ServiceError};

impl From<ServiceError> for Problem {
    /// Converts a service error into the HTTP status and detail returned to the client.
    fn from(error: ServiceError) -> Self {
        use ServiceError::*;

        let (status, message) = match error {
            InvalidSeatSelection => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Supply 1 to 10 distinct seats",
            ),
            HoldInProgress => (StatusCode::CONFLICT, "Hold request still in progress"),
            InventoryNotFound => (StatusCode::NOT_FOUND, "Inventory not found"),
            HoldKeyReused => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Key reused with different seats",
            ),
            SalesClosed => (StatusCode::GONE, "Sales window is closed"),
            SeatAlreadyReserved => (
                StatusCode::CONFLICT,
                "At least one seat is already reserved",
            ),
            CustomerHoldLimitExceeded => (StatusCode::CONFLICT, "Customer hold limit exceeded"),
            SeatNotFound => (StatusCode::NOT_FOUND, "Seat not found"),
            OrderInProgress => (StatusCode::CONFLICT, "Order request still in progress"),
            OrderKeyReused => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "Key reused with a different hold",
            ),
            HoldNotFound => (StatusCode::NOT_FOUND, "Hold not found"),
            HoldInactive => (StatusCode::CONFLICT, "Hold is no longer active"),
            Database(error) => return Self::from(error),
        };

        Self(status, message)
    }
}
