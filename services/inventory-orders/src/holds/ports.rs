//! Persistence ports for reading and reserving holds (L06, L15).

use chrono::{DateTime, Utc};

use crate::domain::{CustomerId, Hold, HoldId, RequestKey, SeatId, SessionId};
use crate::inventory::service::SessionInventory;
use crate::service::ServiceError;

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

/// Reads a hold visible to its customer, in its current state (L15).
pub(crate) trait HoldReader {
    async fn find_hold(
        &self,
        hold: HoldId,
        customer: &CustomerId,
    ) -> Result<Option<Hold>, ServiceError>;
}
