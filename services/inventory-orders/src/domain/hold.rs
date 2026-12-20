//! Hold lifecycle, reserved seats and agreed prices (L15, L16).

use super::{CustomerId, HoldId, IllegalTransition, Money, SeatId, SessionId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Scope of a verified caller's access to hold details (L24).
#[derive(Clone)]
pub(crate) enum HoldReadScope {
    Own(CustomerId),
    All,
}

/// Exhaustive matches make each transition explicit (L08, L16).
///
/// `RELEASED`, in the contract, is not a state yet: no operation of this service releases a hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum HoldState {
    Active,
    Expired,
    Converted,
}

impl HoldState {
    /// The state of a stored hold. Conversion is permanent; otherwise the deadline decides, since a
    /// hold expires without any request (L01): an active hold past its expiry is already expired.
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

    /// Only an active hold can become an order.
    pub(crate) const fn convert(self) -> Result<Self, IllegalTransition<Self>> {
        match self {
            Self::Active => Ok(Self::Converted),
            Self::Expired | Self::Converted => Err(IllegalTransition {
                from: self,
                to: Self::Converted,
            }),
        }
    }

    /// The version of the representation, which changes at every transition (used as the ETag, L11).
    pub(crate) const fn version(self) -> u32 {
        match self {
            Self::Active => 1,
            Self::Expired | Self::Converted => 2,
        }
    }
}

/// A seat of a hold, with the price agreed when the hold was placed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct HoldItem {
    pub seat_id: SeatId,
    pub price_tier_id: String,
    pub unit_price: Money,
}

/// A temporary reservation of seats, as published and as stored when it was placed.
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
    /// The same hold in `state`, with the version of that state.
    pub(crate) fn in_state(mut self, state: HoldState) -> Self {
        self.state = state;
        self.version = state.version();
        self
    }
}
