//! Business rules and transaction boundaries for inventory, holds, and orders.

/// Describes failures that can occur while reserving seats or creating an order.
#[derive(Debug)]
pub(crate) enum ServiceError {
    InvalidSeatSelection,
    HoldInProgress,
    InventoryNotFound,
    HoldKeyReused,
    SalesClosed,
    SeatAlreadyReserved,
    CustomerHoldLimitExceeded,
    SeatNotFound,
    OrderInProgress,
    OrderKeyReused,
    HoldNotFound,
    HoldInactive,
    DatabasePoolTimedOut,
    Database(Box<dyn std::error::Error + Send + Sync>),
}

/// One rule broken by one field of a request, reported in the `errors` member of a 422 (L13, L16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldViolation {
    pub field: String,
    pub code: &'static str,
    pub detail: String,
}

impl FieldViolation {
    pub(crate) fn new(
        field: impl Into<String>,
        code: &'static str,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            field: field.into(),
            code,
            detail: detail.into(),
        }
    }
}

/// A stored value that no longer has the shape the service wrote: a fault of this service, never of the client.
pub(crate) fn corrupt(what: &str) -> ServiceError {
    ServiceError::Database(format!("stored {what} does not have the expected shape").into())
}
