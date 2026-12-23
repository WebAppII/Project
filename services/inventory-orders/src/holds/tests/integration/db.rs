//! Hold persistence, availability and transaction atomicity on PostgreSQL (L19, L22, Lab03).

use crate::service::ServiceError;
use crate::store;
use crate::test_support::{
    closed_inventory, database, held_seat, hold, hold_number, open_inventory, provisioned, seat,
};

// -----------------------------------------------------------------------------
// Reservations and availability
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_on_a_session_without_inventory_is_not_found() {
    // Arrange
    let (_container, db) = database().await;

    // Act
    let outcome = hold(&db, "missing", "customer-1", "key", &[seat(1)]).await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::InventoryNotFound)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_reserves_its_seats_and_totals_their_prices() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(3)).await;

    // Act
    let placed = hold(
        &db,
        "session-main",
        "customer-1",
        "hold-key",
        &[seat(2), seat(1)],
    )
    .await
    .unwrap();

    // Assert
    assert_eq!(placed["total"]["amount"], "24.00");
    assert_eq!(placed["items"][0]["seatId"], "seat-01");
    let mut claimed = store::claimed_seats(&db, "session-main").await.unwrap();
    claimed.sort();
    assert_eq!(claimed, ["seat-01", "seat-02"]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_seat_held_by_another_customer_is_already_reserved() {
    // Arrange
    let (_container, db) = database().await;
    held_seat(&db).await;

    // Act
    let outcome = hold(&db, "session-main", "customer-2", "other-key", &[seat(1)]).await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::SeatAlreadyReserved)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_seat_outside_the_inventory_is_not_found() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(1)).await;

    // Act
    let outcome = hold(&db, "session-main", "customer-1", "key", &[seat(99)]).await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::SeatNotFound)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_after_the_sales_window_is_refused() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-closed", &closed_inventory(1)).await;

    // Act
    let outcome = hold(&db, "session-closed", "customer-1", "key", &[seat(1)]).await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::SalesClosed)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_customer_cannot_hold_more_than_ten_seats_of_a_session() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(11)).await;
    let ten_seats: Vec<String> = (1..=10).map(seat).collect();
    hold(&db, "session-main", "customer-1", "ten-seats", &ten_seats)
        .await
        .unwrap();

    // Act
    let outcome = hold(&db, "session-main", "customer-1", "eleventh", &[seat(11)]).await;

    // Assert
    assert!(matches!(
        outcome,
        Err(ServiceError::CustomerHoldLimitExceeded)
    ));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_seat_claim_can_be_reserved_again() {
    // Arrange
    let (_container, db) = database().await;
    let first = held_seat(&db).await;
    let old_id = hold_number(&first);

    // Advance both deadlines without sleeping or expiring the replay key (L11, L22).
    for statement in [
        "UPDATE holds SET expires_at = now() - interval '1 second' WHERE id = $1",
        "UPDATE seat_claims SET expires_at = now() - interval '1 second' WHERE hold_id = $1",
    ] {
        let result = sqlx::query(statement)
            .bind(old_id)
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(result.rows_affected(), 1);
    }

    let second = hold(&db, "session-main", "customer-2", "new-key", &[seat(1)])
        .await
        .unwrap();

    // Act
    let current_id: i64 = sqlx::query_scalar(
        "SELECT hold_id FROM seat_claims WHERE session_id = $1 AND seat_id = $2 AND expires_at > now()"
    ).bind("session-main").bind(seat(1)).fetch_one(&db).await.unwrap();

    // Assert
    assert_ne!(current_id, old_id);
    assert_eq!(current_id, hold_number(&second));
}

// -----------------------------------------------------------------------------
// All-or-nothing reservations and rollback (L19, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_partial_basket_conflict_reserves_no_additional_seats() {
    // Arrange
    let (_container, db) = database().await;
    let first = held_seat(&db).await;

    // Act
    let result = hold(
        &db,
        "session-main",
        "customer-2",
        "other-key",
        &[seat(2), seat(1)],
    )
    .await;

    // Assert
    assert!(matches!(result, Err(ServiceError::SeatAlreadyReserved)));
    let claims: Vec<(String, i64)> =
        sqlx::query_as("SELECT seat_id, hold_id FROM seat_claims WHERE session_id = $1")
            .bind("session-main")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(claims, vec![(seat(1), hold_number(&first))]);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_failed_idempotency_write_rolls_back_the_entire_hold() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(2)).await;

    // Fail the last write only after the hold and both claims are visible
    // inside this transaction. The trigger lives in this test database only (L19, L22).
    sqlx::raw_sql(
        "CREATE FUNCTION fail_hold_key() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF EXISTS (SELECT 1 FROM holds WHERE id = NEW.hold_id AND response IS NOT NULL)
                AND (SELECT count(*) FROM seat_claims WHERE hold_id = NEW.hold_id) = 2 THEN
                 RAISE EXCEPTION 'forced hold key failure' USING ERRCODE = 'P7001';
             END IF;
             RETURN NEW;
         END;
         $$;
         CREATE TRIGGER fail_hold_key BEFORE INSERT ON hold_idempotency
         FOR EACH ROW EXECUTE FUNCTION fail_hold_key();",
    )
    .execute(&db)
    .await
    .unwrap();

    let result = hold(
        &db,
        "session-main",
        "customer-1",
        "rollback-key",
        &[seat(1), seat(2)],
    )
    .await;

    let Err(ServiceError::Database(source)) = result else {
        panic!("expected a database failure on the idempotency write");
    };

    // Act
    let sql_error = source.downcast_ref::<sqlx::Error>().unwrap();

    // Assert
    assert_eq!(
        sql_error.as_database_error().unwrap().code().as_deref(),
        Some("P7001")
    );

    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM holds),
                (SELECT count(*) FROM seat_claims),
                (SELECT count(*) FROM hold_idempotency)",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(counts, (0, 0, 0));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_invalid_stored_seat_price_does_not_create_a_hold() {
    // Arrange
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

    // Act
    let result = hold(
        &db,
        "session-main",
        "customer-1",
        "invalid-price",
        &[seat(1)],
    )
    .await;

    // Assert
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
