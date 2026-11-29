//! Persistence ports used by the inventory, hold, and order use cases (L15).
//!
//! They speak domain types only: the adapter translates rows and stored snapshots into them (L17).

use chrono::{DateTime, Utc};

use super::{SeatPageCursor, SeatPageOutcome, ServiceError, SessionInventory};
use crate::domain::{CustomerId, Hold, HoldId, Order, OrderId, RequestKey, SeatId, SessionId};

/// Provides the inventory data needed by provisioning and seat availability (L15).
pub(crate) trait InventoryStore {
    async fn configuration(
        &self,
        session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError>;

    async fn insert_configuration(
        &self,
        session: &SessionId,
        configuration: &SessionInventory,
    ) -> Result<bool, ServiceError>;
}

/// Reads an indexed page of the seat map (L18).
pub(crate) trait SeatPageReader {
    async fn seat_page(
        &self,
        session_id: &str,
        sector: Option<&str>,
        cursor: SeatPageCursor,
        limit: usize,
    ) -> Result<SeatPageOutcome, ServiceError>;
}

/// Reads a hold visible to its customer, in its current state (L15).
pub(crate) trait HoldReader {
    async fn find_hold(
        &self,
        hold: HoldId,
        customer: &CustomerId,
    ) -> Result<Option<Hold>, ServiceError>;
}

/// Reads orders visible to their owner (L15).
pub(crate) trait OrderReader {
    async fn find_order(
        &self,
        order: OrderId,
        customer: &CustomerId,
    ) -> Result<Option<Order>, ServiceError>;
}

/// Opens the transaction used by the seat reservation use case (L15).
pub(crate) trait HoldTransactions {
    type Transaction: HoldTransaction;

    async fn begin_hold(&self) -> Result<Self::Transaction, ServiceError>;
}

/// Persistence operations that share one hold transaction (L19).
pub(crate) trait HoldTransaction {
    async fn try_lock_request(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<bool, ServiceError>;

    async fn load_session_configuration(
        &mut self,
        session: &SessionId,
    ) -> Result<Option<SessionInventory>, ServiceError>;

    async fn lock_basket(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        seats: &[SeatId],
    ) -> Result<(), ServiceError>;

    /// The seats and the hold recorded under the key, while its replay window is open.
    async fn find_previous_hold(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
    ) -> Result<Option<(Vec<SeatId>, Hold)>, ServiceError>;

    async fn current_time(&mut self) -> Result<DateTime<Utc>, ServiceError>;

    async fn any_seat_claimed(
        &mut self,
        session: &SessionId,
        requested: &[SeatId],
        now: DateTime<Utc>,
    ) -> Result<bool, ServiceError>;

    async fn active_hold_seat_count(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        now: DateTime<Utc>,
    ) -> Result<i64, ServiceError>;

    async fn insert_hold(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
        expiry: DateTime<Utc>,
        requested: &[SeatId],
    ) -> Result<HoldId, ServiceError>;

    async fn reserve_seats_for_hold(
        &mut self,
        session: &SessionId,
        requested: &[SeatId],
        hold: HoldId,
        now: DateTime<Utc>,
        expiry: DateTime<Utc>,
    ) -> Result<(), ServiceError>;

    async fn save_hold(&mut self, hold: &Hold) -> Result<(), ServiceError>;

    async fn save_hold_idempotency(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        key: &RequestKey,
        hold: HoldId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError>;

    async fn commit(self) -> Result<(), ServiceError>;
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
    async fn save_order_and_convert_hold(&mut self, order: &Order) -> Result<(), ServiceError>;

    async fn save_order_idempotency(
        &mut self,
        customer: &CustomerId,
        key: &RequestKey,
        order: OrderId,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError>;

    async fn commit(self) -> Result<(), ServiceError>;
}
