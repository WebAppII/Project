//! Persistence ports for order cancellations (L06, L15, L19).

use chrono::{DateTime, Utc};

use crate::domain::{Cancellation, CancellationId, Order, OrderId, ReadScope, RequestKey};
use crate::service::ServiceError;

// -----------------------------------------------------------------------------
// Cancellation lookup (L15, L24)
// -----------------------------------------------------------------------------

/// Reads a cancellation within the authenticated caller's scope.
///
/// Missing cancellations and inaccessible orders both return None.
pub(crate) trait CancellationReader {
    async fn find_cancellation(
        &self,
        order: OrderId,
        scope: &ReadScope,
    ) -> Result<Option<Cancellation>, ServiceError>;
}

// -----------------------------------------------------------------------------
// Transaction management (L15, L19)
// -----------------------------------------------------------------------------

/// Opens the local transaction used to accept a cancellation.
pub(crate) trait CancellationTransactions {
    type Transaction: CancellationTransaction;

    async fn begin_cancellation(&self) -> Result<Self::Transaction, ServiceError>;
}

// -----------------------------------------------------------------------------
// Transactional cancellation operations (L11, L19)
// -----------------------------------------------------------------------------

/// Persistence operations performed within one PostgreSQL transaction.
///
/// External payment and ticket operations are coordinated separately
/// by the cancellation saga.
pub(crate) trait CancellationTransaction {
    /// Reject concurrent requests using the same caller and key.
    async fn try_lock_request(
        &mut self,
        caller_id: &str,
        key: &RequestKey,
    ) -> Result<bool, ServiceError>;

    /// Retrieve the original accepted response within its replay window.
    async fn find_previous_cancellation(
        &mut self,
        caller_id: &str,
        key: &RequestKey,
    ) -> Result<Option<Cancellation>, ServiceError>;

    /// Lock the visible order before checking its state and version.
    async fn lock_order(
        &mut self,
        order: OrderId,
        scope: &ReadScope,
    ) -> Result<Option<Order>, ServiceError>;

    /// Read the session start time used by the cancellation deadline.
    async fn session_start(
        &mut self,
        session: &crate::domain::SessionId,
    ) -> Result<DateTime<Utc>, ServiceError>;

    /// Use the database clock for cancellation eligibility.
    async fn current_time(&mut self) -> Result<DateTime<Utc>, ServiceError>;

    /// Each order accepts at most one cancellation.
    async fn cancellation_exists(&mut self, order: OrderId) -> Result<bool, ServiceError>;

    /// Persist the cancellation and preserve its originating request ID.
    async fn insert_cancellation(
        &mut self,
        order: OrderId,
        caller_id: &str,
        reason: &str,
        correlation_id: &str,
        created_at: DateTime<Utc>,
    ) -> Result<CancellationId, ServiceError>;

    /// Persist the updated order state and representation version.
    async fn save_order(&mut self, order: &Order) -> Result<(), ServiceError>;

    /// Store the original response for idempotent retries.
    async fn save_cancellation_idempotency(
        &mut self,
        caller_id: &str,
        key: &RequestKey,
        cancellation: &Cancellation,
    ) -> Result<(), ServiceError>;

    /// Wait for rollback to release the request lock before an immediate retry.
    async fn rollback(self) -> Result<(), ServiceError>;

    /// Commit the cancellation, order update and replay record together.
    async fn commit(self) -> Result<(), ServiceError>;
}

// -----------------------------------------------------------------------------
// Ticketing coordination (L15)
// -----------------------------------------------------------------------------

/// A definitive result bound to the order that Ticketing checked.
/// A negative usage result requires protection against concurrent admission.
pub(crate) struct TicketCheck {
    pub order_id: OrderId,
    pub already_used: bool,
}

/// A real adapter must deduplicate repeated checks, protect the order from
/// concurrent ticket use and reconcile abandoned checks after a timeout.
pub(crate) trait Ticketing: Send + Sync {
    fn check<'a>(
        &'a self,
        order: OrderId,
        caller: &'a str,
        key: &'a RequestKey,
        correlation_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<TicketCheck, ServiceError>> + Send + 'a>,
    >;
}

#[derive(Clone)]
pub(crate) struct TicketingGate {
    pub adapter: std::sync::Arc<dyn Ticketing>,
    pub timeout: std::time::Duration,
}
