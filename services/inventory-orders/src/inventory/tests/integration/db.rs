//! PostgreSQL integration tests for inventory persistence and schema upgrades (L20, L22, Lab03).

use crate::store;
use crate::test_support::{database, empty_database, open_inventory, provisioned, seat};

// -----------------------------------------------------------------------------
// Inventory persistence (L17, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn stores_and_reads_back_an_inventory_configuration() {
    // Arrange
    let (_container, db) = database().await;
    let configuration = open_inventory(2);

    provisioned(&db, "session-main", &configuration).await;

    // Act
    let stored = store::configuration(&db, "session-main").await.unwrap();

    // Assert
    assert_eq!(stored, Some(configuration));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn does_not_overwrite_an_existing_configuration() {
    // Arrange
    let (_container, db) = database().await;
    let original = open_inventory(2);
    provisioned(&db, "session-main", &original).await;
    let mut different = original.clone();
    different["eventId"] = serde_json::json!("different-event");

    let inserted = store::insert_configuration(&db, "session-main", &different)
        .await
        .unwrap();

    // Act
    let stored = store::configuration(&db, "session-main").await.unwrap();

    // Assert
    assert!(!inserted);
    assert_eq!(stored, Some(original));
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn returns_none_for_an_unknown_session() {
    // Arrange
    let (_container, db) = database().await;
    provisioned(&db, "session-main", &open_inventory(2)).await;

    // Act
    let stored = store::configuration(&db, "missing").await.unwrap();

    // Assert
    assert_eq!(stored, None);
}

// -----------------------------------------------------------------------------
// Schema migration and backward compatibility (L20, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn upgrading_the_schema_preserves_existing_seat_maps() {
    // Arrange
    use crate::inventory::service::{SeatPageCursor, SeatPageOutcome, get_seat_page};

    let (_container, db) = empty_database().await;
    let migrations = sqlx::migrate!();

    // Seed version 4 before migration 0005 builds the seat projection (L20).
    migrations.run_to(4, &db).await.unwrap();
    provisioned(&db, "existing-session", &open_inventory(2)).await;

    // Act
    migrations.run(&db).await.unwrap();

    let session = crate::domain::SessionId::new("existing-session").unwrap();
    let first = get_seat_page(&db, &session, Some("Main"), SeatPageCursor::First, 1)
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

    // Assert
    assert_eq!(configuration_version, 1);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].seat_id.as_str(), seat(1));
    assert_eq!(items[0].price.cents(), 1200);
    assert_eq!(next_seat_id.as_deref(), Some("seat-01"));

    let second = get_seat_page(
        &db,
        &session,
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

/// Checks legacy rows and new writes after the price schema expansion (L20, L22).
#[tokio::test]
#[ignore = "requires Docker"]
async fn price_expansion_preserves_existing_rows_and_projects_new_cents() {
    // Arrange
    let (_container, db) = empty_database().await;
    let migrations = sqlx::migrate!();

    // Seed version 7 before migration 0008 adds the nullable price_cents column (L20).
    migrations.run_to(7, &db).await.unwrap();
    provisioned(&db, "before", &open_inventory(1)).await;

    migrations.run(&db).await.unwrap();

    // New inserts populate both price columns while existing rows retain the legacy price.
    let mut config = open_inventory(1);
    config["seats"][0]["unitPrice"]["amount"] = serde_json::json!("12.05");
    provisioned(&db, "after", &config).await;

    // Act
    let rows = sqlx::query_as::<_, (String, String, Option<i64>)>(
        "SELECT session_id, price_amount, price_cents FROM inventory_seats ORDER BY session_id",
    )
    .fetch_all(&db)
    .await
    .unwrap();

    // Assert
    assert_eq!(
        rows,
        vec![
            ("after".into(), "12.05".into(), Some(1205)),
            ("before".into(), "12.00".into(), None)
        ]
    );
}
