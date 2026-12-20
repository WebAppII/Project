//! Orders created from holds and their payment states (L15, L30).

use super::{CustomerId, Hold, HoldId, Money, OrderId, SeatId, SessionId};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The lifecycle of an order, as published. Orders are created `PENDING_PAYMENT`; the other states
/// belong to the payment saga (M4), and are read back from stored orders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum OrderState {
    PendingPayment,
    Paid,
    PaymentFailed,
    CancellationPending,
    Cancelled,
    RefundPending,
    Refunded,
    RefundFailed,
}

/// The state of the payment of an order, as published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) enum PaymentState {
    NotStarted,
    SessionPending,
    Pending,
    Succeeded,
    Failed,
    Cancelled,
    RefundPending,
    Refunded,
    RefundFailed,
}

/// A seat of an order, with the price recorded when the order was created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OrderItem {
    pub order_item_id: String,
    pub seat_id: SeatId,
    pub price_tier_id: String,
    pub unit_price: Money,
}

/// A purchase created from a hold, as published and as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Order {
    pub order_id: OrderId,
    pub customer_id: CustomerId,
    pub session_id: SessionId,
    pub hold_id: HoldId,
    pub items: Vec<OrderItem>,
    pub total: Money,
    pub state: OrderState,
    pub payment_id: Option<String>,
    pub payment_state: PaymentState,
    pub checkout_url: Option<String>,
    pub checkout_expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub version: u32,
}

impl Order {
    /// The order created from `hold`, which has just been converted: it keeps the prices of the hold,
    /// awaits payment, and no payment has started yet.
    pub(crate) fn awaiting_payment(order_id: OrderId, hold: &Hold, now: DateTime<Utc>) -> Self {
        let items = hold
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| OrderItem {
                order_item_id: format!("item_{}_{}", order_id.number(), index + 1),
                seat_id: item.seat_id.clone(),
                price_tier_id: item.price_tier_id.clone(),
                unit_price: item.unit_price.clone(),
            })
            .collect();
        Self {
            order_id,
            customer_id: hold.customer_id.clone(),
            session_id: hold.session_id.clone(),
            hold_id: hold.hold_id,
            items,
            total: hold.total.clone(),
            state: OrderState::PendingPayment,
            payment_id: None,
            payment_state: PaymentState::NotStarted,
            checkout_url: None,
            checkout_expires_at: None,
            created_at: now,
            updated_at: now,
            version: 1,
        }
    }
}
