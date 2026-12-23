//! Use cases for creating and reading orders (L06, L15).

use super::ports::{OrderReader, OrderTransaction, OrderTransactions};
use crate::domain::{
    CustomerId, HoldId, Order, OrderId, OrderState, ReadScope, RequestKey, SessionId,
};
use crate::service::ServiceError;
use serde::Serialize;

// -----------------------------------------------------------------------------
// Order creation (L15, L19)
// -----------------------------------------------------------------------------

/// Converts an active hold into an order awaiting payment.
/// An identical retry returns the original order ID (L11).
pub(crate) async fn create_order(
    orders: &impl OrderTransactions,
    customer: &CustomerId,
    key: &RequestKey,
    hold_id: HoldId,
    correlation_id: &str,
) -> Result<OrderId, ServiceError> {
    let mut tx = orders.begin_order().await?;

    // Prevent concurrent processing of the same customer's idempotency key (L11, L19).
    if !tx.try_lock_request(customer, key).await? {
        return Err(ServiceError::OrderInProgress);
    }

    // Replay the original order ID without creating another payment task
    // or replacing its correlation ID (L11, L25).
    if let Some((order_id, recorded_hold)) = tx.find_previous_order(customer, key).await? {
        if recorded_hold != hold_id {
            return Err(ServiceError::OrderKeyReused);
        }
        tx.commit().await?;
        return Ok(order_id);
    }

    let (session, seats) = tx
        .find_hold_basket(hold_id, customer)
        .await?
        .ok_or(ServiceError::HoldNotFound)?;

    tx.lock_basket(&session, customer, &seats).await?;

    // The hold may have expired or been converted while waiting for the locks (L19).
    let hold = tx.read_locked_hold(hold_id).await?;

    // The domain enforces the transition from ACTIVE to CONVERTED (L16).
    let converted = hold
        .state
        .convert()
        .map_err(|_| ServiceError::HoldInactive)?;
    let hold = hold.in_state(converted);

    let (order_id, now) = tx.insert_order(hold_id, customer, key).await?;
    let order = Order::awaiting_payment(order_id, &hold, now);

    // Persist the order, hold conversion, seat claims, payment task
    // and idempotency record in the same transaction (L19).
    tx.save_order_and_convert_hold(&order, correlation_id)
        .await?;
    tx.save_order_idempotency(customer, key, order_id, now)
        .await?;
    tx.commit().await?;

    // Emit only for a committed creation, never for a replay (L11, L25).
    tracing::info!(event = "order_created", order_id = %order_id, "Creation committed");
    Ok(order_id)
}

// -----------------------------------------------------------------------------
// Order lookup (L15, L24)
// -----------------------------------------------------------------------------

/// Loads an order within the caller's read scope (L24).
pub(crate) async fn get_visible_order(
    orders: &impl OrderReader,
    order: OrderId,
    scope: &ReadScope,
) -> Result<Option<Order>, ServiceError> {
    orders.find_order(order, scope).await
}

// -----------------------------------------------------------------------------
// Customer order history (L15, L18)
// -----------------------------------------------------------------------------

pub(crate) struct OrderPage {
    pub items: Vec<Order>,
    pub next: Option<OrderId>,
}

/// Fetch one extra order to distinguish a full last page from a partial result.
pub(crate) async fn list_orders(
    orders: &impl super::ports::OrderHistory,
    customer: &CustomerId,
    after: Option<OrderId>,
    limit: u8,
) -> Result<Option<OrderPage>, ServiceError> {
    let Some(mut items) = orders
        .page_after(customer, after, i64::from(limit) + 1)
        .await?
    else {
        return Ok(None);
    };
    let next = if items.len() > usize::from(limit) {
        items.pop();
        items.last().map(|order| order.order_id)
    } else {
        None
    };
    Ok(Some(OrderPage { items, next }))
}

// -----------------------------------------------------------------------------
// Ticketing order context (L15, L24)
// -----------------------------------------------------------------------------

/// Minimal order information required by the Ticketing service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TicketOrderContext {
    pub order_id: OrderId,
    pub customer_id: CustomerId,
    pub session_id: SessionId,
    pub state: OrderState,
    pub expected_ticket_count: usize,
}

/// Returns the order context only when the supplied customer owns the order.
///
/// Ticketing uses the order state and item count to determine ticket eligibility.
/// Missing orders and ownership mismatches are indistinguishable (L24).
pub(crate) async fn get_ticket_order_context(
    orders: &impl OrderReader,
    order_id: OrderId,
    customer: &CustomerId,
) -> Result<Option<TicketOrderContext>, ServiceError> {
    let scope = ReadScope::Own(customer.clone());

    let Some(order) = orders.find_order(order_id, &scope).await? else {
        return Ok(None);
    };

    Ok(Some(TicketOrderContext {
        order_id: order.order_id,
        customer_id: order.customer_id,
        session_id: order.session_id,
        state: order.state,
        expected_ticket_count: order.items.len(),
    }))
}
