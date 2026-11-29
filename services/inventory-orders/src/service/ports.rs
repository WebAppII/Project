//! Persistence ports used by the inventory, hold, and order use cases (L15).

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::{HoldForOrder, PendingOrder, SeatPageCursor, SeatPageOutcome, ServiceError};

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

/// Provides the inventory data needed by provisioning and seat availability (L15).
pub(crate) trait InventoryStore {
    async fn configuration(&self, session_id: &str) -> Result<Option<Value>, ServiceError>;

    async fn insert_configuration(
        &self,
        session_id: &str,
        configuration: &Value,
    ) -> Result<bool, ServiceError>;
}

/// Reads the creation snapshot and status flags for a customer's hold (L15).
pub(crate) trait HoldReader {
    async fn find_hold(
        &self,
        hold_id: i64,
        customer: &str,
    ) -> Result<Option<(Value, DateTime<Utc>, DateTime<Utc>, bool)>, ServiceError>;
}

/// Reads orders visible to their owner (L15).
pub(crate) trait OrderReader {
    async fn find_order(
        &self,
        order_id: i64,
        customer: &str,
    ) -> Result<Option<Value>, ServiceError>;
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
        session: &str,
        customer: &str,
        key: &str,
    ) -> Result<bool, ServiceError>;

    async fn load_session_configuration(
        &mut self,
        session: &str,
    ) -> Result<Option<Value>, ServiceError>;

    async fn lock_basket(
        &mut self,
        session: &str,
        customer: &str,
        seats: &[String],
    ) -> Result<(), ServiceError>;

    async fn find_previous_hold(
        &mut self,
        session: &str,
        customer: &str,
        key: &str,
    ) -> Result<Option<(Vec<String>, Value)>, ServiceError>;

    async fn current_time(&mut self) -> Result<DateTime<Utc>, ServiceError>;

    async fn any_seat_claimed(
        &mut self,
        session: &str,
        requested: &[String],
        now: DateTime<Utc>,
    ) -> Result<bool, ServiceError>;

    async fn active_hold_seat_count(
        &mut self,
        session: &str,
        customer: &str,
        now: DateTime<Utc>,
    ) -> Result<i64, ServiceError>;

    async fn insert_hold(
        &mut self,
        session: &str,
        customer: &str,
        key: &str,
        expiry: DateTime<Utc>,
        requested: &[String],
    ) -> Result<i64, ServiceError>;

    async fn reserve_seats_for_hold(
        &mut self,
        session: &str,
        requested: &[String],
        hold_id: i64,
        now: DateTime<Utc>,
        expiry: DateTime<Utc>,
    ) -> Result<(), ServiceError>;

    async fn save_hold_response(
        &mut self,
        hold_id: i64,
        response: &Value,
    ) -> Result<(), ServiceError>;

    async fn save_hold_idempotency(
        &mut self,
        session: &str,
        customer: &str,
        key: &str,
        hold_id: i64,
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
    async fn try_lock_request(&mut self, customer: &str, key: &str) -> Result<bool, ServiceError>;

    async fn find_previous_order(
        &mut self,
        customer: &str,
        key: &str,
    ) -> Result<Option<(i64, i64)>, ServiceError>;

    async fn find_hold_basket(
        &mut self,
        hold_id: i64,
        customer: &str,
    ) -> Result<Option<(String, Vec<String>)>, ServiceError>;

    async fn lock_basket(
        &mut self,
        session: &str,
        customer: &str,
        seats: &[String],
    ) -> Result<(), ServiceError>;

    async fn read_locked_hold(&mut self, hold_id: i64) -> Result<HoldForOrder, ServiceError>;

    async fn insert_order(
        &mut self,
        hold_id: i64,
        customer: &str,
        key: &str,
    ) -> Result<(i64, DateTime<Utc>), ServiceError>;

    async fn save_order_and_convert_hold(
        &mut self,
        order: &PendingOrder,
    ) -> Result<(), ServiceError>;

    async fn save_order_idempotency(
        &mut self,
        customer: &str,
        key: &str,
        order_id: i64,
        created_at: DateTime<Utc>,
    ) -> Result<(), ServiceError>;

    async fn commit(self) -> Result<(), ServiceError>;
}
