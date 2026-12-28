//! Cancellation eligibility, visibility and idempotent retries (L11, L16, L21).

use crate::cancellations::ports::CancellationReader;
use crate::cancellations::service::{
    check_cancellation_eligibility, get_visible_cancellation, replay_cancellation,
};
use crate::domain::{Cancellation, CancellationId, CustomerId, OrderId, OrderState, ReadScope};
use crate::service::ServiceError;
use chrono::{DateTime, Duration, TimeZone, Utc};

// -----------------------------------------------------------------------------
// Shared fixtures
// -----------------------------------------------------------------------------

fn session_start() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 7, 10, 20, 0, 0)
        .single()
        .unwrap()
}

fn cancellation() -> Cancellation {
    Cancellation::requested(
        CancellationId::new(1).unwrap(),
        OrderId::new(7).unwrap(),
        "I can no longer attend.".to_owned(),
        session_start() - Duration::hours(48),
    )
}

// -----------------------------------------------------------------------------
// Cancellation eligibility (L16)
// -----------------------------------------------------------------------------

#[test]
fn pending_payment_and_paid_orders_allow_cancellation_requests() {
    // Arrange
    let starts_at = session_start();
    let now = starts_at - Duration::hours(48);

    for state in [OrderState::PendingPayment, OrderState::Paid] {
        // Act
        let result = check_cancellation_eligibility(state, starts_at, now);

        // Assert
        assert!(result.is_ok(), "{state:?}");
    }
}

#[test]
fn incompatible_order_states_reject_cancellation_requests() {
    // Arrange
    let starts_at = session_start();
    let now = starts_at - Duration::hours(48);

    for state in [
        OrderState::PaymentFailed,
        OrderState::CancellationPending,
        OrderState::Cancelled,
        OrderState::RefundPending,
        OrderState::Refunded,
        OrderState::RefundFailed,
    ] {
        // Act
        let result = check_cancellation_eligibility(state, starts_at, now);

        // Assert
        assert!(
            matches!(result, Err(ServiceError::OrderNotCancellable)),
            "{state:?}"
        );
    }
}

#[test]
fn an_eligible_order_is_accepted_exactly_at_the_deadline() {
    // Arrange
    let starts_at = session_start();
    let now = starts_at - Duration::hours(24);

    // Act
    let result = check_cancellation_eligibility(OrderState::Paid, starts_at, now);

    // Assert
    assert!(result.is_ok());
}

#[test]
fn an_eligible_order_is_rejected_after_the_deadline() {
    // Arrange
    let starts_at = session_start();
    let now = starts_at - Duration::hours(23);

    // Act
    let result = check_cancellation_eligibility(OrderState::Paid, starts_at, now);

    // Assert
    assert!(matches!(
        result,
        Err(ServiceError::CancellationDeadlinePassed)
    ));
}

// -----------------------------------------------------------------------------
// Idempotent retries (L11)
// -----------------------------------------------------------------------------

#[test]
fn an_identical_retry_returns_the_original_response() {
    // Arrange
    let previous = cancellation();

    // Act
    let result =
        replay_cancellation(previous.clone(), previous.order_id, &previous.reason).unwrap();

    // Assert
    assert_eq!(result, previous);
}

#[test]
fn reusing_a_key_for_another_order_is_rejected() {
    // Arrange
    let previous = cancellation();

    // Act
    let result = replay_cancellation(
        previous,
        OrderId::new(8).unwrap(),
        "I can no longer attend.",
    );

    // Assert
    assert!(matches!(result, Err(ServiceError::CancellationKeyReused)));
}

#[test]
fn reusing_a_key_with_a_different_reason_is_rejected() {
    // Arrange
    let previous = cancellation();

    // Act
    let result = replay_cancellation(previous, OrderId::new(7).unwrap(), "Different reason");

    // Assert
    assert!(matches!(result, Err(ServiceError::CancellationKeyReused)));
}

// -----------------------------------------------------------------------------
// Cancellation visibility (L15, L24)
// -----------------------------------------------------------------------------

struct FakeCancellationReader {
    expected_scope: ReadScope,
    result: Option<Cancellation>,
}

impl CancellationReader for FakeCancellationReader {
    async fn find_cancellation(
        &self,
        order: OrderId,
        scope: &ReadScope,
    ) -> Result<Option<Cancellation>, ServiceError> {
        assert_eq!(order, OrderId::new(7).unwrap());

        match (&self.expected_scope, scope) {
            (ReadScope::All, ReadScope::All) => {}
            (ReadScope::Own(expected), ReadScope::Own(actual)) => {
                assert_eq!(expected, actual);
            }
            _ => panic!("unexpected cancellation read scope"),
        }

        Ok(self.result.clone())
    }
}

#[tokio::test]
async fn customers_read_cancellations_with_their_own_scope() {
    // Arrange
    let scope = ReadScope::Own(CustomerId::new("customer-1").unwrap());

    let expected = cancellation();

    let reader = FakeCancellationReader {
        expected_scope: scope.clone(),
        result: Some(expected.clone()),
    };

    // Act
    let result = get_visible_cancellation(&reader, expected.order_id, &scope)
        .await
        .unwrap();

    // Assert
    assert_eq!(result, Some(expected));
}

#[tokio::test]
async fn administrators_read_cancellations_with_unrestricted_scope() {
    // Arrange
    let expected = cancellation();

    let reader = FakeCancellationReader {
        expected_scope: ReadScope::All,
        result: Some(expected.clone()),
    };

    // Act
    let result = get_visible_cancellation(&reader, expected.order_id, &ReadScope::All)
        .await
        .unwrap();

    // Assert
    assert_eq!(result, Some(expected));
}

#[tokio::test]
async fn a_missing_or_invisible_cancellation_returns_none() {
    // Arrange
    let scope = ReadScope::Own(CustomerId::new("customer-2").unwrap());

    let reader = FakeCancellationReader {
        expected_scope: scope.clone(),
        result: None,
    };

    // Act
    let result = get_visible_cancellation(&reader, OrderId::new(7).unwrap(), &scope)
        .await
        .unwrap();

    // Assert
    assert!(result.is_none());
}
