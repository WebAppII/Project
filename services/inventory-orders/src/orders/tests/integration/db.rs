//! Order creation, ownership and atomicity on PostgreSQL (L19, L22, Lab03).

use crate::domain::{CustomerId, HoldId, RequestKey};
use crate::orders::service::create_order;
use crate::service::ServiceError;
use crate::store;
use crate::test_support::{database, held_seat, hold, hold_number, order_of, seat};

// -----------------------------------------------------------------------------
// Hold conversion and seat allocation (L19)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_converts_its_hold_and_keeps_the_seats_claimed() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;

    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    // Act
    let stored = store::find_order(&db, order_id, "customer-1")
        .await
        .unwrap()
        .unwrap();

    // Assert
    assert_eq!(stored["orderId"], format!("ord_{order_id}"));
    assert_eq!(stored["state"], "PENDING_PAYMENT");
    let (_, expires_at, checked_at, converted) =
        store::find_hold(&db, hold_number(&held), "customer-1")
            .await
            .unwrap()
            .unwrap();
    assert!(expires_at > checked_at);
    assert!(converted);
    assert_eq!(
        store::claimed_seats(&db, "session-main").await.unwrap(),
        ["seat-01"]
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_second_order_on_a_converted_hold_is_refused() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    order_of(&db, &held, "order-key").await.unwrap();

    // Act
    let outcome = order_of(&db, &held, "another-order-key").await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::HoldInactive)));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_hold_releases_its_seats_and_cannot_become_an_order() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;

    // Expire the hold and its claim without waiting ten minutes (L22).
    for expire in [
        "UPDATE holds SET expires_at = now() - interval '1 second' WHERE id = $1",
        "UPDATE seat_claims SET expires_at = now() - interval '1 second' WHERE hold_id = $1",
    ] {
        sqlx::query(expire)
            .bind(hold_number(&held))
            .execute(&db)
            .await
            .unwrap();
    }

    // Act
    let outcome = order_of(&db, &held, "order-key").await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::HoldInactive)));
    let (_, expires_at, checked_at, _) = store::find_hold(&db, hold_number(&held), "customer-1")
        .await
        .unwrap()
        .unwrap();
    assert!(expires_at <= checked_at);
    assert!(
        store::claimed_seats(&db, "session-main")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn converted_seat_claims_survive_the_original_hold_expiry() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let hold_id = hold_number(&held);
    order_of(&db, &held, "order-key").await.unwrap();

    // Move only the original deadline. Conversion must already have cleared the claim expiry.

    // Act
    let updated = sqlx::query(
        "UPDATE holds SET expires_at = clock_timestamp() - interval '1 second' WHERE id = $1",
    )
    .bind(hold_id)
    .execute(&db)
    .await
    .unwrap();

    // Assert
    assert_eq!(updated.rows_affected(), 1);
    let attempt = hold(&db, "session-main", "customer-2", "other-key", &[seat(1)]).await;

    assert!(matches!(attempt, Err(ServiceError::SeatAlreadyReserved)));
    let claim: (i64, bool) = sqlx::query_as(
        "SELECT hold_id, expires_at IS NULL FROM seat_claims WHERE session_id = $1 AND seat_id = $2"
    ).bind("session-main").bind(seat(1)).fetch_one(&db).await.unwrap();
    assert_eq!(claim, (hold_id, true));
}

// -----------------------------------------------------------------------------
// Failure handling and transaction rollback (L19, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_corrupt_hold_snapshot_cannot_be_converted_into_an_order() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let hold_id = hold_number(&held);

    sqlx::query("UPDATE holds SET response = '{}'::jsonb WHERE id = $1")
        .bind(hold_id)
        .execute(&db)
        .await
        .unwrap();

    // Act
    let outcome = order_of(&db, &held, "corrupt-hold-order").await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::Database(_))));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM orders WHERE hold_id = $1")
        .bind(hold_id)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_payment_task_failure_rolls_back_the_order_and_hold_conversion() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let hold_id = hold_number(&held);

    // Fail payment task insertion after the order and hold changes (L19).
    sqlx::query(
        "ALTER TABLE start_payment_tasks
         ADD CONSTRAINT reject_payment_task_in_test CHECK (false) NOT VALID",
    )
    .execute(&db)
    .await
    .unwrap();

    // Act
    let outcome = order_of(&db, &held, "order-rollback-key").await;

    // Assert
    assert!(matches!(outcome, Err(ServiceError::Database(_))));

    let order_count: i64 = sqlx::query_scalar("SELECT count(*) FROM orders")
        .fetch_one(&db)
        .await
        .unwrap();
    let payment_task_count: i64 = sqlx::query_scalar("SELECT count(*) FROM start_payment_tasks")
        .fetch_one(&db)
        .await
        .unwrap();
    let (_, expires_at, checked_at, converted) = store::find_hold(&db, hold_id, "customer-1")
        .await
        .unwrap()
        .unwrap();
    let claim_expiry: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT expires_at FROM seat_claims WHERE hold_id = $1")
            .bind(hold_id)
            .fetch_one(&db)
            .await
            .unwrap();

    assert_eq!(order_count, 0);
    assert_eq!(payment_task_count, 0);
    assert!(!converted);
    assert!(expires_at > checked_at);
    assert_eq!(claim_expiry, Some(expires_at));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_failed_idempotency_write_rolls_back_the_payment_task() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let hold_id = hold_number(&held);
    let (_, original_expiry, _, _) = store::find_hold(&db, hold_id, "customer-1")
        .await
        .unwrap()
        .unwrap();

    // The trigger fires only if the task is already visible inside this transaction.
    // The private SQLSTATE identifies the intended failure (L19, L22).
    sqlx::raw_sql(
        "CREATE FUNCTION reject_order_key() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF EXISTS (SELECT 1 FROM start_payment_tasks WHERE order_id = NEW.order_id) THEN
                 RAISE EXCEPTION 'forced order key failure' USING ERRCODE = 'P7002';
             END IF;
             RETURN NEW;
         END;
         $$;
         CREATE TRIGGER reject_order_key BEFORE INSERT ON order_idempotency
         FOR EACH ROW EXECUTE FUNCTION reject_order_key();",
    )
    .execute(&db)
    .await
    .unwrap();

    // Act
    let result = order_of(&db, &held, "rollback-key").await;

    let Err(ServiceError::Database(source)) = result else {
        panic!("expected a database failure while saving the order key");
    };
    let error = source.downcast_ref::<sqlx::Error>().unwrap();

    // Assert
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("P7002")
    );
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM orders),
                (SELECT count(*) FROM start_payment_tasks),
                (SELECT count(*) FROM order_idempotency)",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(counts, (0, 0, 0));
    let state: (bool, Option<chrono::DateTime<chrono::Utc>>) = sqlx::query_as(
        "SELECT h.converted, c.expires_at FROM holds h
         JOIN seat_claims c ON c.hold_id = h.id WHERE h.id = $1 AND c.seat_id = $2",
    )
    .bind(hold_id)
    .bind(seat(1))
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(state, (false, Some(original_expiry)));
}

// -----------------------------------------------------------------------------
// Customer ownership (L24)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn customers_cannot_read_or_convert_another_customers_hold_or_read_their_order() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;
    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    // Act
    let foreign_order = create_order(
        &db,
        &CustomerId::new("customer-2").unwrap(),
        &RequestKey::unchecked("key"),
        HoldId::new(hold_number(&held)).unwrap(),
        "test-order-request",
    )
    .await;

    // Assert
    assert!(matches!(foreign_order, Err(ServiceError::HoldNotFound)));
    assert!(
        store::find_hold(&db, hold_number(&held), "customer-2")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        store::find_order(&db, order_id, "customer-2")
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn history_migration_indexes_preexisting_orders() {
    // Arrange
    use crate::test_support::{empty_database, held_seat, order_of};
    let (_container, db) = empty_database().await;
    let migrations = sqlx::migrate!();
    migrations.run_to(9, &db).await.unwrap();
    let hold = held_seat(&db).await;
    order_of(&db, &hold, "legacy-order").await.unwrap();
    migrations.run(&db).await.unwrap();

    // Act
    let indexed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM orders WHERE created_at = (response ->> 'createdAt')::timestamptz",
    )
    .fetch_one(&db)
    .await
    .unwrap();

    // Assert
    assert_eq!(indexed, 1);
}
