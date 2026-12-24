//! Use cases and eligibility rules for order cancellations (L15, L16).

use super::ports::{CancellationReader, CancellationTransaction, CancellationTransactions};
use super::validation::CancellationRequest;
use crate::domain::{Cancellation, OrderId, OrderState, ReadScope, within_cancellation_window};
use crate::domain::{CustomerId, RequestKey};
use crate::service::ServiceError;
use crate::service::corrupt;
use chrono::{DateTime, Utc};

// -----------------------------------------------------------------------------
// Cancellation lookup (L15, L24)
// -----------------------------------------------------------------------------

/// Returns the cancellation visible to the authenticated caller.
pub(crate) async fn get_visible_cancellation(
    cancellations: &impl CancellationReader,
    order: OrderId,
    scope: &ReadScope,
) -> Result<Option<Cancellation>, ServiceError> {
    cancellations.find_cancellation(order, scope).await
}

// -----------------------------------------------------------------------------
// Cancellation eligibility (L16)
// -----------------------------------------------------------------------------

/// Check the local eligibility rules for a new cancellation request.
///
/// Ticket usage must be verified separately before accepting the request.
/// System compensation is independent of the customer cancellation deadline.
pub(super) fn check_cancellation_eligibility(
    state: OrderState,
    starts_at: DateTime<Utc>,
    requested_at: DateTime<Utc>,
) -> Result<(), ServiceError> {
    match state {
        OrderState::PendingPayment | OrderState::Paid => {}
        OrderState::PaymentFailed
        | OrderState::CancellationPending
        | OrderState::Cancelled
        | OrderState::RefundPending
        | OrderState::Refunded
        | OrderState::RefundFailed => {
            return Err(ServiceError::OrderNotCancellable);
        }
    }

    if !within_cancellation_window(starts_at, requested_at) {
        return Err(ServiceError::CancellationDeadlinePassed);
    }

    Ok(())
}

// -----------------------------------------------------------------------------
// Idempotent cancellation retries (L11)
// -----------------------------------------------------------------------------

/// Compare the original accepted request with the current request.
///
/// A matching replay returns the original response before checking
/// the current ETag, cancellation deadline or order state.
pub(super) fn replay_cancellation(
    previous: Cancellation,
    order: OrderId,
    reason: &str,
) -> Result<Cancellation, ServiceError> {
    if previous.order_id != order || previous.reason != reason {
        return Err(ServiceError::CancellationKeyReused);
    }

    Ok(previous)
}

// -----------------------------------------------------------------------------
// Local acceptance of a cancellation (L11, L19, L24)
// -----------------------------------------------------------------------------

/// The authenticated subject scopes retries, including administrator requests.
pub(super) enum CancellationCaller {
    Customer(CustomerId),
    Administrator(String),
}

/// Ticketing must prevent concurrent admission before granting clearance.
/// A missing decision cannot authorise a new cancellation.
pub(super) enum TicketDecision {
    Pending,
    Used,
    Cleared(OrderId),
}

pub(super) enum Acceptance {
    AwaitingTicketCheck,
    Created(Cancellation),
    Replayed(Cancellation),
}

pub(super) struct CancellationCommand {
    pub caller: CancellationCaller,
    pub order_id: OrderId,
    pub key: RequestKey,
    pub input: CancellationRequest,
    pub correlation_id: String,
}

/// Run a local transaction only. An external check must run after this
/// function returns and all local locks have been released.
pub(super) async fn accept_cancellation(
    store: &impl CancellationTransactions,
    command: &CancellationCommand,
    matches_version: impl FnOnce(u32) -> bool + Send,
    tickets: TicketDecision,
) -> Result<Acceptance, ServiceError> {
    let mut tx = store.begin_cancellation().await?;
    let result = match accept_in_transaction(&mut tx, command, matches_version, tickets).await {
        Ok(result) => result,
        Err(error) => {
            // Dropping a SQLx transaction only queues rollback. A retry may use another connection.
            tx.rollback().await?;
            return Err(error);
        }
    };
    tx.commit().await?;
    if matches!(result, Acceptance::Created(_)) {
        tracing::info!(event = "cancellation_requested", order_id = %command.order_id, "Cancellation committed");
    }
    Ok(result)
}

async fn accept_in_transaction(
    tx: &mut impl CancellationTransaction,
    command: &CancellationCommand,
    matches_version: impl FnOnce(u32) -> bool + Send,
    tickets: TicketDecision,
) -> Result<Acceptance, ServiceError> {
    let (caller, scope) = match &command.caller {
        CancellationCaller::Customer(id) => (id.as_str(), ReadScope::Own(id.clone())),
        CancellationCaller::Administrator(subject) => (subject.as_str(), ReadScope::All),
    };
    let id = command.order_id;
    let key = &command.key;
    let reason = &command.input.reason;
    if !tx.try_lock_request(caller, key).await? {
        return Err(ServiceError::CancellationInProgress);
    }

    let mut order = tx
        .lock_order(id, &scope)
        .await?
        .ok_or(ServiceError::OrderNotFound)?;
    if let Some(previous) = tx.find_previous_cancellation(caller, key).await? {
        let response = replay_cancellation(previous, id, reason)?;
        return Ok(Acceptance::Replayed(response));
    }
    if !matches_version(order.version) {
        return Err(ServiceError::PreconditionFailed);
    }
    if tx.cancellation_exists(id).await? {
        return Err(ServiceError::CancellationAlreadyRequested);
    }
    let starts_at = tx.session_start(&order.session_id).await?;
    let now = tx.current_time().await?;
    check_cancellation_eligibility(order.state, starts_at, now)?;

    match tickets {
        TicketDecision::Used => return Err(ServiceError::TicketAlreadyUsed),
        TicketDecision::Cleared(checked) if checked == id => {}
        _ => return Ok(Acceptance::AwaitingTicketCheck),
    }

    let cid = tx
        .insert_cancellation(id, caller, reason, &command.correlation_id, now)
        .await?;
    let cancellation = Cancellation::requested(cid, id, reason.clone(), now);
    order.state = OrderState::CancellationPending;
    order.version = order
        .version
        .checked_add(1)
        .ok_or_else(|| corrupt("order version"))?;
    order.updated_at = now;
    tx.save_order(&order).await?;
    tx.save_cancellation_idempotency(caller, key, &cancellation)
        .await?;
    Ok(Acceptance::Created(cancellation))
}

// -----------------------------------------------------------------------------
// External verification without holding a database transaction (L19)
// -----------------------------------------------------------------------------

pub(super) async fn request_cancellation(
    store: &impl CancellationTransactions,
    command: &CancellationCommand,
    matches: impl Fn(u32) -> bool + Sync + Send,
    gate: &super::ports::TicketingGate,
) -> Result<Cancellation, ServiceError> {
    // Replays, authorisation failures and stale versions require no remote call.
    match accept_cancellation(store, command, &matches, TicketDecision::Pending).await? {
        Acceptance::Replayed(value) | Acceptance::Created(value) => return Ok(value),
        Acceptance::AwaitingTicketCheck => {}
    }
    let caller = match &command.caller {
        CancellationCaller::Customer(id) => id.as_str(),
        CancellationCaller::Administrator(subject) => subject.as_str(),
    };
    let check = tokio::time::timeout(
        gate.timeout,
        gate.adapter.check(
            command.order_id,
            caller,
            &command.key,
            &command.correlation_id,
        ),
    )
    .await
    .map_err(|_| ServiceError::TicketingUnavailable)??;
    if check.order_id != command.order_id {
        return Err(ServiceError::TicketingUnavailable);
    }
    let decision = if check.already_used {
        TicketDecision::Used
    } else {
        TicketDecision::Cleared(check.order_id)
    };
    // Recheck local invariants under a fresh lock after the external call.
    match accept_cancellation(store, command, matches, decision).await? {
        Acceptance::Created(value) | Acceptance::Replayed(value) => Ok(value),
        Acceptance::AwaitingTicketCheck => Err(ServiceError::TicketingUnavailable),
    }
}
