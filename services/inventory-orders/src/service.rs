//! Application failures and field violations shared across features (L15, L16).

// -----------------------------------------------------------------------------
// Application errors
// -----------------------------------------------------------------------------

/// Typed failures are mapped to HTTP problems at the web boundary (L08, L13).
#[derive(Debug, thiserror::Error)]
pub(crate) enum ServiceError {
    #[error("invalid seat selection")]
    InvalidSeatSelection,
    #[error("hold request already in progress")]
    HoldInProgress,
    #[error("inventory not found")]
    InventoryNotFound,
    #[error("idempotency key reused for different seats")]
    HoldKeyReused,
    #[error("sales window closed")]
    SalesClosed,
    #[error("seat already reserved")]
    SeatAlreadyReserved,
    #[error("customer hold limit exceeded")]
    CustomerHoldLimitExceeded,
    #[error("seat not found")]
    SeatNotFound,
    #[error("order request already in progress")]
    OrderInProgress,
    #[error("idempotency key reused for a different hold")]
    OrderKeyReused,
    #[error("order not found")]
    OrderNotFound,
    #[error("cancellation request already in progress")]
    CancellationInProgress,
    #[error("idempotency key reused for a different cancellation request")]
    CancellationKeyReused,
    #[error("an order cancellation already exists")]
    CancellationAlreadyRequested,
    #[error("the cancellation deadline has passed")]
    CancellationDeadlinePassed,
    #[error("the order cannot be cancelled in its current state")]
    OrderNotCancellable,
    #[error("at least one ticket has already been used")]
    TicketAlreadyUsed,
    #[error("ticket verification unavailable")]
    TicketingUnavailable,
    #[error("hold not found")]
    HoldNotFound,
    #[error("hold is no longer active")]
    HoldInactive,
    #[error("the resource version does not match the supplied precondition")]
    PreconditionFailed,
    #[error("timed out waiting for a database connection")]
    DatabasePoolTimedOut,
    // Keep the cause for diagnostics and omit its details from Display (L25).
    #[error("database operation failed")]
    Database(#[source] Box<dyn std::error::Error + Send + Sync>),
}

// -----------------------------------------------------------------------------
// Field validation
// -----------------------------------------------------------------------------

/// One field violation in the errors array of a 422 problem (L13, L16).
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

// -----------------------------------------------------------------------------
// Invalid persisted data
// -----------------------------------------------------------------------------

/// Classifies invalid stored data as an internal failure (L13).
pub(crate) fn corrupt(what: &str) -> ServiceError {
    ServiceError::Database(format!("stored {what} does not have the expected shape").into())
}
