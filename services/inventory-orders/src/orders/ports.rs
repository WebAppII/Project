//! Persistence ports for creating and reading orders (L06, L15).
//!
//! The adapter maps database rows and stored snapshots to domain types (L17).

use chrono::{DateTime, Utc};

use crate::domain::{
    CustomerId, Hold, HoldId, Order, OrderId, ReadScope, RequestKey, SeatId, SessionId,
};
use crate::service::ServiceError;

// -----------------------------------------------------------------------------
// Order lookup (L15, L24)
// -----------------------------------------------------------------------------

/// Reads an order within the verified caller’s scope (L24).
pub(crate) trait OrderReader {
    async fn find_order(
        &self,
        order: OrderId,
        scope: &ReadScope,
    ) -> Result<Option<Order>, ServiceError>;
}

// -----------------------------------------------------------------------------
// Transaction management (L15, L19)
// -----------------------------------------------------------------------------

/// Opens the transaction used by the order creation use case (L15).
pub(crate) trait OrderTransactions {
    type Transaction: OrderTransaction;

    async fn begin_order(&self) -> Result<Self::Transaction, ServiceError>;
}

// -----------------------------------------------------------------------------
// Transactional order operations (L19)
// -----------------------------------------------------------------------------

/// Persistence operations that share one order transaction (L19).
pub(crate) trait OrderTransaction {
    /// Returns false immediately if another transaction holds this customer's key (L11, L19).
    async fn try_lock_request(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<bool, ServiceError>;

    /// Returns the original order and hold IDs while the replay key is valid (L11).
    async fn find_previous_order(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<Option<(OrderId, HoldId)>, ServiceError>;

    /// Finds the session and seats of a hold owned by the customer.
    async fn find_hold_basket(
        &mut self,
        hold: HoldId,
        customer: &CustomerId,
    ) -> Result<Option<(SessionId, Vec<SeatId>)>, ServiceError>;

    /// Locks the customer quota and then the seat rows in ascending seat ID order (L19).
    async fn lock_basket(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        seats: &[SeatId],
    ) -> Result<(), ServiceError>;

    /// Rechecks the hold state after acquiring the basket locks (L19).
    async fn read_locked_hold(&mut self, hold: HoldId) -> Result<Hold, ServiceError>;

    async fn insert_order(
        &mut self,
        hold: HoldId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<(OrderId, DateTime<Utc>), ServiceError>;

    /// Saves the order, converts the hold and preserves the seat claims (L19).
    /// Records a durable StartPayment task with the original correlation ID (L25).
    async fn save_order_and_convert_hold(
        &mut self,
        order: &Order,
        correlation_id: &str,
    ) -> Result<(), ServiceError>;

    /// Links the key to the order for the 24-hour replay window (L11).
    async fn save_order_idempotency(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
        order: OrderId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError>;

    async fn commit(self) -> Result<(), ServiceError>;
}

// -----------------------------------------------------------------------------
// Customer order history (L15, L18)
// -----------------------------------------------------------------------------

pub(crate) trait OrderHistory {
    /// None means the cursor does not identify an order owned by this customer.
    async fn page_after(
        &self,
        customer: &CustomerId,
        after: Option<OrderId>,
        count: i64,
    ) -> Result<Option<Vec<Order>>, ServiceError>;
}
