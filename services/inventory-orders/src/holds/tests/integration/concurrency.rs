//! PostgreSQL locking, overselling prevention and customer quotas (L19, L22).
//! These tests call the service directly with independent transactions.

use crate::service::ServiceError;
use crate::store;
use crate::test_support::{database, hold, open_inventory, provisioned, seat};

#[tokio::test]
#[ignore = "requires Docker"]
async fn fifty_concurrent_holds_reserve_one_seat_exactly_once() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;

    // Use a distinct key per customer so all requests compete for the seat (L22).
    let attempts: Vec<_> = (1..=50)
        .map(|buyer| {
            let db = db.clone();
            tokio::spawn(async move {
                hold(
                    &db,
                    "session-main",
                    &format!("buyer-{buyer}"),
                    &format!("key-{buyer}"),
                    &[seat(1)],
                )
                .await
            })
        })
        .collect();
    let mut outcomes = Vec::new();

    // Act
    for attempt in attempts {
        outcomes.push(attempt.await.unwrap());
    }

    // Assert
    assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
    assert!(
        outcomes
            .iter()
            .filter(|outcome| outcome.is_err())
            .all(|outcome| matches!(outcome, Err(ServiceError::SeatAlreadyReserved))),
        "every refused hold must be a seat conflict"
    );
    assert_eq!(
        store::claimed_seats(&db, "session-main").await.unwrap(),
        ["seat-01"]
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_lock_on_one_seat_does_not_block_a_hold_on_another_seat() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(2)).await;

    let mut locked_seat = db.begin().await.unwrap();
    sqlx::query(
        "SELECT seat_id FROM inventory_seats
         WHERE session_id = $1 AND seat_id = $2 FOR NO KEY UPDATE",
    )
    .bind("session-main")
    .bind(seat(1))
    .fetch_one(&mut *locked_seat)
    .await
    .unwrap();

    // The second seat can be reserved while the first row is still locked (L19).
    let requested = [seat(2)];

    // Act
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        hold(&db, "session-main", "customer-2", "other-seat", &requested),
    )
    .await
    .expect("the hold on the second seat should not wait for the first seat lock")
    .unwrap();

    // Assert
    assert_eq!(result["items"][0]["seatId"], "seat-02");
    locked_seat.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn concurrent_holds_for_one_customer_respect_the_session_limit() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(12)).await;

    let first_basket: Vec<String> = (1..=6).map(seat).collect();
    let second_basket: Vec<String> = (7..=12).map(seat).collect();

    // Act
    let (first, second) = tokio::join!(
        hold(
            &db,
            "session-main",
            "customer-1",
            "first-basket",
            &first_basket
        ),
        hold(
            &db,
            "session-main",
            "customer-1",
            "second-basket",
            &second_basket
        ),
    );

    // Assert
    assert!(
        matches!(
            (&first, &second),
            (Ok(_), Err(ServiceError::CustomerHoldLimitExceeded))
                | (Err(ServiceError::CustomerHoldLimitExceeded), Ok(_))
        ),
        "expected one accepted basket and one rejected by the customer limit"
    );
    assert_eq!(
        store::claimed_seats(&db, "session-main")
            .await
            .unwrap()
            .len(),
        6
    );
}
