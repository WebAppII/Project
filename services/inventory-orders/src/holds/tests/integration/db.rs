//! Holds on PostgreSQL (L22, Lab03 db_tests).
use crate::service::ServiceError;
use crate::store;
use crate::test_support::{
    closed_inventory, database, held_seat, hold, open_inventory, provisioned, seat,
    unreachable_database,
};

#[tokio::test]
async fn an_invalid_seat_selection_is_refused_before_touching_the_database() {
    let db = unreachable_database();
    let selections: [(&str, Vec<String>); 4] = [
        ("no seats", vec![]),
        ("a blank seat", vec![String::new()]),
        ("the same seat twice", vec![seat(1), seat(1)]),
        ("eleven seats", (1..=11).map(seat).collect()),
    ];

    for (case, seats) in selections {
        let outcome = hold(&db, "session-main", "customer-1", "key", &seats).await;
        assert!(
            matches!(outcome, Err(ServiceError::InvalidSeatSelection)),
            "{case}"
        );
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_on_a_session_without_inventory_is_not_found() {
    let (_container, db) = database().await;

    let outcome = hold(&db, "missing", "customer-1", "key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::InventoryNotFound)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_reserves_its_seats_and_totals_their_prices() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(3)).await;

    let placed = hold(
        &db,
        "session-main",
        "customer-1",
        "hold-key",
        &[seat(2), seat(1)],
    )
    .await
    .unwrap();

    assert_eq!(placed["total"]["amount"], "24.00");
    assert_eq!(placed["items"][0]["seatId"], "seat-01");
    let mut claimed = store::claimed_seats(&db, "session-main").await.unwrap();
    claimed.sort();
    assert_eq!(claimed, ["seat-01", "seat-02"]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_retried_with_the_same_key_returns_the_stored_hold() {
    let (_container, db) = database().await;
    let first = held_seat(&db).await;

    let retry = hold(&db, "session-main", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap();

    assert_eq!(retry, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_hold_key_can_be_reused() {
    let (_container, db) = database().await;
    let first = held_seat(&db).await;

    // Move the request key past its replay window while keeping the hold (L11).
    sqlx::query(
        "UPDATE hold_idempotency
         SET expires_at = clock_timestamp() - interval '1 second'
         WHERE session_id = $1 AND customer_id = $2 AND request_key = $3",
    )
    .bind("session-main")
    .bind("customer-1")
    .bind("hold-key")
    .execute(&db)
    .await
    .unwrap();

    let second = hold(&db, "session-main", "customer-1", "hold-key", &[seat(2)])
        .await
        .unwrap();

    assert_ne!(second["holdId"], first["holdId"]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_key_reused_for_other_seats_is_refused() {
    let (_container, db) = database().await;
    held_seat(&db).await;

    let outcome = hold(&db, "session-main", "customer-1", "hold-key", &[seat(2)]).await;

    assert!(matches!(outcome, Err(ServiceError::HoldKeyReused)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_whose_key_is_being_processed_is_in_progress() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;
    // Another request holds the advisory lock of the same session, customer and key
    let mut in_flight = db.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 6830))")
        .bind("session-main:customer-1:busy-key")
        .execute(&mut *in_flight)
        .await
        .unwrap();

    let outcome = hold(&db, "session-main", "customer-1", "busy-key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::HoldInProgress)));
    in_flight.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_seat_held_by_another_customer_is_already_reserved() {
    let (_container, db) = database().await;
    held_seat(&db).await;

    let outcome = hold(&db, "session-main", "customer-2", "other-key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::SeatAlreadyReserved)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_seat_outside_the_inventory_is_not_found() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;

    let outcome = hold(&db, "session-main", "customer-1", "key", &[seat(99)]).await;

    assert!(matches!(outcome, Err(ServiceError::SeatNotFound)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_after_the_sales_window_is_refused() {
    let (_container, db) = database().await;
    provisioned(&db, "session-closed", &closed_inventory(1)).await;

    let outcome = hold(&db, "session-closed", "customer-1", "key", &[seat(1)]).await;

    assert!(matches!(outcome, Err(ServiceError::SalesClosed)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_customer_cannot_hold_more_than_ten_seats_of_a_session() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(11)).await;
    let ten_seats: Vec<String> = (1..=10).map(seat).collect();
    hold(&db, "session-main", "customer-1", "ten-seats", &ten_seats)
        .await
        .unwrap();

    let outcome = hold(&db, "session-main", "customer-1", "eleventh", &[seat(11)]).await;

    assert!(matches!(
        outcome,
        Err(ServiceError::CustomerHoldLimitExceeded)
    ));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn fifty_concurrent_holds_reserve_one_seat_exactly_once() {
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
    for attempt in attempts {
        outcomes.push(attempt.await.unwrap());
    }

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
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        hold(&db, "session-main", "customer-2", "other-seat", &requested),
    )
    .await
    .expect("the hold on the second seat should not wait for the first seat lock")
    .unwrap();

    assert_eq!(result["items"][0]["seatId"], "seat-02");
    locked_seat.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn concurrent_holds_for_one_customer_respect_the_session_limit() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(12)).await;

    let first_basket: Vec<String> = (1..=6).map(seat).collect();
    let second_basket: Vec<String> = (7..=12).map(seat).collect();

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

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_invalid_stored_seat_price_does_not_create_a_hold() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;

    sqlx::query(
        "UPDATE inventory
         SET configuration = jsonb_set(
             configuration, '{seats,0,unitPrice,amount}', to_jsonb('invalid'::text)
         )
         WHERE session_id = $1",
    )
    .bind("session-main")
    .execute(&db)
    .await
    .unwrap();

    let result = hold(
        &db,
        "session-main",
        "customer-1",
        "invalid-price",
        &[seat(1)],
    )
    .await;

    assert!(matches!(result, Err(ServiceError::Database(_))));
    assert!(
        store::claimed_seats(&db, "session-main")
            .await
            .unwrap()
            .is_empty()
    );

    let hold_count: i64 = sqlx::query_scalar("SELECT count(*) FROM holds WHERE session_id = $1")
        .bind("session-main")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(hold_count, 0);
}
