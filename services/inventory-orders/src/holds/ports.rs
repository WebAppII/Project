//! Persistence ports for reading and reserving holds (L06, L15).

use chrono::{DateTime, Utc};

use crate::domain::{CustomerId, Hold, HoldId, ReadScope, RequestKey, SeatId, SessionId};
use crate::inventory::SessionInventory;
use crate::service::ServiceError;

// -----------------------------------------------------------------------------
// Transaction management (L15, L19)
// -----------------------------------------------------------------------------

/// Opens the transaction used by the seat reservation use case (L15).
pub(crate) trait HoldTransactions {
    type Transaction: HoldTransaction;

    /// A positive hint must be verified against durable claims (L29).
    async fn contention_hint(&self, _session: &SessionId, _seats: &[SeatId]) -> bool {
        false
    }

    async fn begin_hold(&self) -> Result<Self::Transaction, ServiceError>;
}

// -----------------------------------------------------------------------------
// Transactional hold operations (L15, L19)
// -----------------------------------------------------------------------------

/// Persistence operations that share one hold transaction (L19).
pub(crate) trait HoldTransaction {
    /// Tries to lock the idempotency key for this customer and session (L11, L19).
    /// Returns `false` immediately if another transaction holds the lock.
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

    /// Locks the customer quota for this session, then locks the requested
    /// seats in ascending seat ID order (L19).
    async fn lock_basket(
        &mut self,
        session: &SessionId,
        customer: &CustomerId,
        seats: &[SeatId],
    ) -> Result<(), ServiceError>;

    /// Returns the requested seats and original hold response while the
    /// idempotency key is valid (L11).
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

    /// Links the key to the hold so retries can replay the original response (L11).
    /// The replay window lasts 24 hours from `created_at`.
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

// -----------------------------------------------------------------------------
// Hold lookup (L15)
// -----------------------------------------------------------------------------

/// Reads a hold within the verified caller’s scope (L15, L24).
pub(crate) trait HoldReader {
    async fn find_hold(
        &self,
        hold: HoldId,
        scope: &ReadScope,
    ) -> Result<Option<Hold>, ServiceError>;
}

// -----------------------------------------------------------------------------
// Hold release (L11, L15, L19)
// -----------------------------------------------------------------------------

/// Releases an owner's hold after checking the current version
/// under the same locks used by checkout (L11, L19).
pub(crate) trait HoldReleaser {
    async fn release_owned(
        &self,
        hold: HoldId,
        customer: &CustomerId,
        matches_version: impl FnOnce(u32) -> bool + Send,
    ) -> Result<(), ServiceError>;
}
