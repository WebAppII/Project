//! Reject invalid baskets before starting a transaction (L15, L21).

use crate::domain::{CustomerId, RequestKey, SeatId, SessionId};
use crate::holds::{ports::HoldTransactions, service::place_hold};
use crate::service::ServiceError;

/// No pool or connection is created. Any attempt to start a transaction fails the test.
struct NoTransactions;

impl HoldTransactions for NoTransactions {
    type Transaction = <sqlx::PgPool as HoldTransactions>::Transaction;

    async fn begin_hold(&self) -> Result<Self::Transaction, ServiceError> {
        panic!("invalid input must be rejected before beginning a transaction")
    }
}

#[tokio::test]
async fn an_invalid_seat_selection_is_refused_before_touching_the_database() {
    // Arrange
    let session = SessionId::new("session-main").unwrap();
    let customer = CustomerId::new("customer-1").unwrap();
    let key = RequestKey::unchecked("key");
    let seat = |n: usize| SeatId::new(format!("seat-{n}")).unwrap();
    let selections = [
        ("no seats", vec![]),
        ("the same seat twice", vec![seat(1), seat(1)]),
        ("eleven seats", (1..=11).map(seat).collect()),
    ];

    for (case, seats) in selections {
        // Act
        let outcome = place_hold(&NoTransactions, &session, &customer, &key, seats).await;

        // Assert
        assert!(
            matches!(outcome, Err(ServiceError::InvalidSeatSelection)),
            "{case}"
        );
    }
}
