//! Inventory on PostgreSQL (L22, Lab03 db_tests).
use crate::store;
use crate::test_support::{database, empty_database, open_inventory, provisioned, seat};

#[tokio::test]
#[ignore = "requires Docker"]
async fn upgrading_the_schema_preserves_existing_seat_maps() {
    use crate::inventory::service::{SeatPageCursor, SeatPageOutcome, get_seat_page};

    let (_container, db) = empty_database().await;
    let migrations = sqlx::migrate!();

    // Store a seat map using the schema before the projection (L20).
    migrations.run_to(4, &db).await.unwrap();
    provisioned(&db, "existing-session", &open_inventory(2)).await;

    migrations.run(&db).await.unwrap();

    let first = get_seat_page(
        &db,
        "existing-session",
        Some("Main"),
        SeatPageCursor::First,
        1,
    )
    .await
    .unwrap();

    let SeatPageOutcome::Found {
        configuration_version,
        items,
        next_seat_id,
    } = first
    else {
        panic!("the migrated session should have a seat page");
    };

    assert_eq!(configuration_version, 1);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].seat_id.as_str(), seat(1));
    assert_eq!(items[0].price_amount, "12.00");
    assert_eq!(next_seat_id.as_deref(), Some("seat-01"));

    let second = get_seat_page(
        &db,
        "existing-session",
        Some("Main"),
        SeatPageCursor::AfterSeat(next_seat_id.unwrap()),
        1,
    )
    .await
    .unwrap();

    let SeatPageOutcome::Found {
        items,
        next_seat_id,
        ..
    } = second
    else {
        panic!("the migrated session should have a second seat page");
    };

    assert_eq!(items.len(), 1);
    assert_eq!(items[0].seat_id.as_str(), seat(2));
    assert!(next_seat_id.is_none());
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_provisioned_configuration_is_stored_once_and_read_back_unchanged() {
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(2)).await;

    let second_insert = store::insert_configuration(&db, "session-main", &open_inventory(2))
        .await
        .unwrap();

    assert!(!second_insert);
    assert_eq!(
        store::configuration(&db, "session-main").await.unwrap(),
        Some(open_inventory(2))
    );
    assert_eq!(store::configuration(&db, "missing").await.unwrap(), None);
}
