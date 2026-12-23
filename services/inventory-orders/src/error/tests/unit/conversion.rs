//! Stable problem codes for service failures (L13).

use crate::{error::Problem, service::ServiceError};

/// Distinct 409 causes are distinguishable by code.
#[test]
fn conflicts_have_distinct_codes() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let codes = [
        ServiceError::SeatAlreadyReserved,
        ServiceError::CustomerHoldLimitExceeded,
        ServiceError::HoldInProgress,
        ServiceError::HoldInactive,
    ]
    .map(|error| Problem::from(error).class.code);

    // Assert
    assert_eq!(
        codes,
        [
            "seat_already_reserved",
            "customer_hold_limit_exceeded",
            "idempotency_key_in_progress",
            "hold_inactive"
        ]
    );
}

#[test]
fn every_service_error_maps_to_its_problem_class() {
    // Arrange
    let cases = [
        (ServiceError::InvalidSeatSelection, "validation_failed"),
        (ServiceError::HoldInProgress, "idempotency_key_in_progress"),
        (ServiceError::InventoryNotFound, "inventory_not_found"),
        (ServiceError::HoldKeyReused, "idempotency_key_reused"),
        (ServiceError::SalesClosed, "sales_closed"),
        (ServiceError::SeatAlreadyReserved, "seat_already_reserved"),
        (
            ServiceError::CustomerHoldLimitExceeded,
            "customer_hold_limit_exceeded",
        ),
        (ServiceError::SeatNotFound, "seat_not_found"),
        (ServiceError::OrderInProgress, "idempotency_key_in_progress"),
        (ServiceError::OrderKeyReused, "idempotency_key_reused"),
        (ServiceError::OrderNotFound, "order_not_found"),
        (
            ServiceError::CancellationInProgress,
            "idempotency_key_in_progress",
        ),
        (
            ServiceError::CancellationKeyReused,
            "idempotency_key_reused",
        ),
        (
            ServiceError::CancellationAlreadyRequested,
            "cancellation_already_requested",
        ),
        (
            ServiceError::CancellationDeadlinePassed,
            "cancellation_deadline_passed",
        ),
        (ServiceError::OrderNotCancellable, "order_not_cancellable"),
        (ServiceError::TicketingUnavailable, "ticketing_unavailable"),
        (ServiceError::TicketAlreadyUsed, "ticket_already_used"),
        (ServiceError::HoldNotFound, "hold_not_found"),
        (ServiceError::HoldInactive, "hold_inactive"),
        (ServiceError::PreconditionFailed, "precondition_failed"),
        (
            ServiceError::from(sqlx::Error::RowNotFound),
            "internal_error",
        ),
        (
            ServiceError::from(sqlx::Error::PoolTimedOut),
            "service_overloaded",
        ),
    ];

    for (error, expected) in cases {
        // Act
        let actual = Problem::from(error).class.code;

        // Assert
        assert_eq!(actual, expected);
    }
}
