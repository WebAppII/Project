//! Local cancellation persistence, replay and rollback (L11, L19, L22).

use super::db::create_order;
use crate::cancellations::ports::{CancellationTransaction, CancellationTransactions};
use crate::domain::{Cancellation, CustomerId, OrderId, OrderState, ReadScope, RequestKey};
use crate::test_support::database;

const CALLER: &str = "customer-1";

#[tokio::test]
#[ignore = "requires Docker"]
async fn concurrent_retries_are_rejected_only_for_the_same_caller_and_key() {
    // Arrange
    let (_container, db) = database().await;
    let key = RequestKey::unchecked("cancel");
    let mut a = db.begin_cancellation().await.unwrap();

    // Act
    let mut b = db.begin_cancellation().await.unwrap();

    // Assert
    assert!(a.try_lock_request(CALLER, &key).await.unwrap());
    assert!(!b.try_lock_request(CALLER, &key).await.unwrap());
    assert!(b.try_lock_request("customer-2", &key).await.unwrap());
    a.commit().await.unwrap();
    assert!(b.try_lock_request(CALLER, &key).await.unwrap());
}

// Exercise the adapter directly, without simulating external authorisation.
async fn stage(
    tx: &mut impl CancellationTransaction,
    id: OrderId,
    key: &RequestKey,
) -> Cancellation {
    assert!(tx.try_lock_request(CALLER, key).await.unwrap());
    let scope = ReadScope::Own(CustomerId::new(CALLER).unwrap());
    let mut order = tx.lock_order(id, &scope).await.unwrap().unwrap();
    let now = tx.current_time().await.unwrap();
    assert!(tx.session_start(&order.session_id).await.unwrap() > now);
    assert!(!tx.cancellation_exists(id).await.unwrap());
    let cid = tx
        .insert_cancellation(id, CALLER, "Unavailable", "test-request", now)
        .await
        .unwrap();
    let cancellation = Cancellation::requested(cid, id, "Unavailable".to_owned(), now);
    order.state = OrderState::CancellationPending;
    order.version += 1;
    order.updated_at = now;
    tx.save_order(&order).await.unwrap();
    tx.save_cancellation_idempotency(CALLER, key, &cancellation)
        .await
        .unwrap();
    cancellation
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn rollback_discards_the_cancellation_order_update_and_replay() {
    // Arrange
    let (_container, db) = database().await;
    let id = create_order(&db).await;
    let key = RequestKey::unchecked("cancel");
    let mut tx = db.begin_cancellation().await.unwrap();
    stage(&mut tx, id, &key).await;
    tx.rollback().await.unwrap();

    // Act
    let mut check = db.begin_cancellation().await.unwrap();

    // Assert
    assert!(!check.cancellation_exists(id).await.unwrap());
    assert!(
        check
            .find_previous_cancellation(CALLER, &key)
            .await
            .unwrap()
            .is_none()
    );
    let order = check
        .lock_order(id, &ReadScope::All)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(order.state, OrderState::PendingPayment);
    assert_eq!(order.version, 1);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn commit_preserves_the_original_response_until_expiry() {
    // Arrange
    let (_container, db) = database().await;
    let id = create_order(&db).await;
    let key = RequestKey::unchecked("cancel");
    let mut tx = db.begin_cancellation().await.unwrap();
    let other = ReadScope::Own(CustomerId::new("customer-2").unwrap());

    // Act
    let actual = tx.lock_order(id, &other).await.unwrap();

    // Assert
    assert!(actual.is_none());
    let original = stage(&mut tx, id, &key).await;
    CancellationTransaction::commit(tx).await.unwrap();
    sqlx::query(
        "UPDATE order_cancellations SET state='WAITING_PAYMENT_RESOLUTION' WHERE order_id=$1",
    )
    .bind(id.number())
    .execute(&db)
    .await
    .unwrap();
    let mut check = db.begin_cancellation().await.unwrap();
    let order = check
        .lock_order(id, &ReadScope::All)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(order.state, OrderState::CancellationPending);
    assert_eq!(order.version, 2);
    assert_eq!(
        check
            .find_previous_cancellation(CALLER, &key)
            .await
            .unwrap(),
        Some(original)
    );
    assert!(
        check
            .find_previous_cancellation("customer-2", &key)
            .await
            .unwrap()
            .is_none()
    );
    check.commit().await.unwrap();

    sqlx::query("UPDATE cancellation_idempotency SET expires_at=now() - interval '1 minute'")
        .execute(&db)
        .await
        .unwrap();
    let mut check = db.begin_cancellation().await.unwrap();
    assert!(
        check
            .find_previous_cancellation(CALLER, &key)
            .await
            .unwrap()
            .is_none()
    );
    check.commit().await.unwrap();
    crate::store::purge_expired_idempotency_keys(&db)
        .await
        .unwrap();
    let remaining: i64 = sqlx::query_scalar("SELECT count(*) FROM cancellation_idempotency")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(remaining, 0);
    let mut check = db.begin_cancellation().await.unwrap();
    assert!(check.cancellation_exists(id).await.unwrap());
}
