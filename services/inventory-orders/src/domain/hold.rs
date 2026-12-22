//! Hold lifecycle, reserved seats and agreed prices (L15, L16).

use super::{CustomerId, HoldId, IllegalTransition, Money, SeatId, SessionId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

// -----------------------------------------------------------------------------
// Hold lifecycle (L16)
// -----------------------------------------------------------------------------

/// Exhaustive matches make each transition explicit (L08, L16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum HoldState {
    Active,
    Expired,
    Released,
    Converted,
}

impl HoldState {
    /// Derives the state of a hold that has not been explicitly released.
    /// Conversion is permanent and expiry is determined by the deadline.
    pub(crate) fn at(
        converted: bool,
        expires_at: DateTime<Utc>,
        checked_at: DateTime<Utc>,
    ) -> Self {
        match (converted, expires_at <= checked_at) {
            (true, _) => Self::Converted,
            (false, true) => Self::Expired,
            (false, false) => Self::Active,
        }
    }

    /// Only an active hold can become an order (L16).
    pub(crate) const fn convert(self) -> Result<Self, IllegalTransition<Self>> {
        match self {
            Self::Active => Ok(Self::Converted),
            Self::Expired | Self::Released | Self::Converted => Err(IllegalTransition {
                from: self,
                to: Self::Converted,
            }),
        }
    }

    /// The representation version changes at every transition (L11).
    pub(crate) const fn version(self) -> u32 {
        match self {
            Self::Active => 1,
            Self::Expired | Self::Released | Self::Converted => 2,
        }
    }
}

// -----------------------------------------------------------------------------
// Hold items
// -----------------------------------------------------------------------------

/// A reserved seat with the price agreed when the hold was placed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HoldItem {
    pub seat_id: SeatId,
    pub price_tier_id: String,
    pub unit_price: Money,
}

// -----------------------------------------------------------------------------
// Hold
// -----------------------------------------------------------------------------

/// A temporary reservation of seats, as published and stored at creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Hold {
    pub hold_id: HoldId,
    pub session_id: SessionId,
    pub customer_id: CustomerId,
    pub items: Vec<HoldItem>,
    pub total: Money,
    pub state: HoldState,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub version: u32,
}

impl Hold {
    /// Updates the hold state and its representation version together.
    pub(crate) fn in_state(mut self, state: HoldState) -> Self {
        self.state = state;
        self.version = state.version();
        self
    }
}
