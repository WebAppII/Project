//! Use cases for creating and reading orders (L06, L15).

use super::ports::{OrderReader, OrderTransaction, OrderTransactions};
use crate::domain::{CustomerId, HoldId, Order, OrderId, ReadScope, RequestKey};
use crate::service::ServiceError;

/// Converts an active hold into a pending-payment order.
/// Commits the order, hold conversion, seat claims, and payment task together (L19).
/// Saves the idempotency record in the same transaction so a retry can return the original order ID (L11).
pub(crate) async fn create_order(
    orders: &impl OrderTransactions,
    customer: &CustomerId,
    key: &RequestKey,
    hold_id: HoldId,
    correlation_id: &str,
) -> Result<OrderId, ServiceError> {
    let mut tx = orders.begin_order().await?;
    if !tx.try_lock_request(customer, key).await? {
        return Err(ServiceError::OrderInProgress);
    }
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
    let hold = tx.read_locked_hold(hold_id).await?;
    // The lifecycle decides: only an active hold becomes an order (L16)
    let converted = hold
        .state
        .convert()
        .map_err(|_| ServiceError::HoldInactive)?;
    let hold = hold.in_state(converted);

    let (order_id, now) = tx.insert_order(hold_id, customer, key).await?;
    let order = Order::awaiting_payment(order_id, &hold, now);
    // A replay returns above, preserving the original task's correlation ID (L11, L25).
    tx.save_order_and_convert_hold(&order, correlation_id)
        .await?;
    tx.save_order_idempotency(customer, key, order_id, now)
        .await?;
    tx.commit().await?;
    // Emit only for a committed creation, never for a replay (L11, L25).
    tracing::info!(event = "order_created", order_id = %order_id, "Creation committed");
    Ok(order_id)
}

/// Loads an order within the caller's read scope (L24).
pub(crate) async fn get_visible_order(
    orders: &impl OrderReader,
    order: OrderId,
    scope: &ReadScope,
) -> Result<Option<Order>, ServiceError> {
    orders.find_order(order, scope).await
}
