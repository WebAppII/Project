//! Full order cancellation and its lifecycle (L15, L16, L30).

use super::{CancellationId, OrderId};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

// -----------------------------------------------------------------------------
// Cancellation lifecycle
// -----------------------------------------------------------------------------

/// Progress of a full order cancellation, as defined by OpenAPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum CancellationState {
    Requested,
    WaitingPaymentResolution,
    RefundPending,
    WaitingTicketRevocation,
    Completed,
    Failed,
}

// -----------------------------------------------------------------------------
// Cancellation eligibility
// -----------------------------------------------------------------------------

/// Customers and administrators must request cancellation at least
/// 24 hours before the session starts.
///
/// System compensation follows a separate policy (L30).
pub(crate) fn within_cancellation_window(
    starts_at: DateTime<Utc>,
    requested_at: DateTime<Utc>,
) -> bool {
    starts_at.signed_duration_since(requested_at) >= Duration::hours(24)
}

// -----------------------------------------------------------------------------
// Cancellation representation
// -----------------------------------------------------------------------------

/// A full order cancellation and its current progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Cancellation {
    pub cancellation_id: CancellationId,
    pub order_id: OrderId,
    pub reason: String,
    pub state: CancellationState,
    pub seats_released: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Cancellation {
    /// An accepted cancellation starts with its seats still reserved.
    pub(crate) fn requested(
        cancellation_id: CancellationId,
        order_id: OrderId,
        reason: String,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            cancellation_id,
            order_id,
            reason,
            state: CancellationState::Requested,
            seats_released: false,
            created_at: now,
            updated_at: now,
        }
    }
}
