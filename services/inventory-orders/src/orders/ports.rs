//! Persistence ports for creating and reading orders (L06, L15).
//!
//! They speak domain types only: the adapter translates rows and stored snapshots into them (L17).

use chrono::{DateTime, Utc};

use crate::domain::{CustomerId, Hold, HoldId, Order, OrderId, RequestKey, SeatId, SessionId};
use crate::service::ServiceError;

/// Reads orders visible to their owner (L15).
pub(crate) trait OrderReader {
    async fn find_order(
        &self,
        order: OrderId,
        customer: &CustomerId,
    ) -> Result<Option<Order>, ServiceError>;
}

/// Opens the transaction used by the order creation use case (L15).
pub(crate) trait OrderTransactions {
    type Transaction: OrderTransaction;

    async fn begin_order(&self) -> Result<Self::Transaction, ServiceError>;
}

/// Persistence operations that share one order transaction (L19).
pub(crate) trait OrderTransaction {
    async fn try_lock_request(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<bool, ServiceError>;

    /// The order recorded under the key and the hold it was created from, while the window is open.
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

    async fn lock_basket(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        seats: &[SeatId],
    ) -> Result<(), ServiceError>;

    /// Re-reads the hold after its basket has been locked.
    async fn read_locked_hold(&mut self, hold: HoldId) -> Result<Hold, ServiceError>;

    async fn insert_order(
        &mut self,
        hold: HoldId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<(OrderId, DateTime<Utc>), ServiceError>;

    /// Saves the order, records the converted hold and keeps its seats claimed for the order.
    async fn save_order_and_convert_hold(
        &mut self,
        order: &Order,
        correlation_id: &str,
    ) -> Result<(), ServiceError>;

    async fn save_order_idempotency(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
        order: OrderId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError>;

    async fn commit(self) -> Result<(), ServiceError>;
}
