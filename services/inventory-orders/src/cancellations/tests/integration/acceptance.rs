//! Local acceptance with explicit ticket decisions supplied by tests (L22).

use super::db::create_order;
use crate::cancellations::ports::{CancellationTransaction, CancellationTransactions};
use crate::cancellations::service::{
    Acceptance, CancellationCaller, CancellationCommand, TicketDecision, accept_cancellation,
};
use crate::cancellations::validation::CancellationRequest;
use crate::domain::{CustomerId, OrderId, OrderState, ReadScope, RequestKey};
use crate::service::ServiceError;
use crate::test_support::database;

fn command(id: OrderId) -> CancellationCommand {
    CancellationCommand {
        caller: CancellationCaller::Customer(CustomerId::new("customer-1").unwrap()),
        order_id: id,
        key: RequestKey::unchecked("cancel-key"),
        input: CancellationRequest {
            reason: "Unavailable".into(),
        },
        correlation_id: "request-1".into(),
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn missing_or_unrelated_clearance_and_used_tickets_do_not_change_the_order() {
    // Arrange
    let (_container, db) = database().await;
    let id = create_order(&db).await;
    let cmd = command(id);

    // Act
    for decision in [
        TicketDecision::Pending,
        TicketDecision::Cleared(OrderId::new(id.number() + 1).unwrap()),
    ] {
        assert!(matches!(
            accept_cancellation(&db, &cmd, |v| v == 1, decision)
                .await
                .unwrap(),
            Acceptance::AwaitingTicketCheck
        ));
    }

    // Assert
    assert!(matches!(
        accept_cancellation(&db, &cmd, |v| v == 1, TicketDecision::Used).await,
        Err(ServiceError::TicketAlreadyUsed)
    ));
    let mut tx = db.begin_cancellation().await.unwrap();
    assert!(!tx.cancellation_exists(id).await.unwrap());
    assert!(
        tx.find_previous_cancellation("customer-1", &cmd.key)
            .await
            .unwrap()
            .is_none()
    );
    let order = tx.lock_order(id, &ReadScope::All).await.unwrap().unwrap();
    assert_eq!(order.state, OrderState::PendingPayment);
    assert_eq!(order.version, 1);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_accepted_retry_precedes_the_version_and_ticket_checks() {
    // Arrange
    let (_container, db) = database().await;
    let id = create_order(&db).await;
    let mut cmd = command(id);
    let Acceptance::Created(first) =
        accept_cancellation(&db, &cmd, |v| v == 1, TicketDecision::Cleared(id))
            .await
            .unwrap()
    else {
        panic!("expected creation")
    };

    // Act
    let Acceptance::Replayed(replayed) = accept_cancellation(
        &db,
        &cmd,
        |_| panic!("unexpected version check"),
        TicketDecision::Pending,
    )
    .await
    .unwrap() else {
        panic!("expected replay")
    };

    // Assert
    assert_eq!(first, replayed);
    cmd.input.reason = "Changed reason".into();
    assert!(matches!(
        accept_cancellation(&db, &cmd, |_| false, TicketDecision::Pending).await,
        Err(ServiceError::CancellationKeyReused)
    ));
    let mut tx = db.begin_cancellation().await.unwrap();
    let order = tx.lock_order(id, &ReadScope::All).await.unwrap().unwrap();
    assert_eq!(order.state, OrderState::CancellationPending);
    assert_eq!(order.version, 2);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn access_and_version_are_checked_before_acceptance() {
    // Arrange
    let (_container, db) = database().await;
    let id = create_order(&db).await;
    let mut cmd = command(id);

    // Act
    cmd.caller = CancellationCaller::Customer(CustomerId::new("customer-2").unwrap());

    // Assert
    assert!(matches!(
        accept_cancellation(&db, &cmd, |_| true, TicketDecision::Cleared(id)).await,
        Err(ServiceError::OrderNotFound)
    ));
    cmd.caller = CancellationCaller::Administrator("admin-1".into());
    assert!(matches!(
        accept_cancellation(&db, &cmd, |_| false, TicketDecision::Cleared(id)).await,
        Err(ServiceError::PreconditionFailed)
    ));
    assert!(matches!(
        accept_cancellation(&db, &cmd, |v| v == 1, TicketDecision::Cleared(id))
            .await
            .unwrap(),
        Acceptance::Created(_)
    ));
    cmd.caller = CancellationCaller::Customer(CustomerId::new("customer-1").unwrap());
    assert!(matches!(
        accept_cancellation(&db, &cmd, |v| v == 2, TicketDecision::Pending).await,
        Err(ServiceError::CancellationAlreadyRequested)
    ));
}
