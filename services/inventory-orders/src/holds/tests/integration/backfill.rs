//! Upgrade legacy holds and orders using the original migrations (L20, L22).

use crate::test_support::empty_database;

#[tokio::test]
#[ignore = "requires Docker"]
async fn backfill_preserves_active_claims_and_unexpired_replay_windows() {
    // Arrange
    let (_container, db) = empty_database().await;
    let migrations = sqlx::migrate!();
    migrations.run_to(1, &db).await.unwrap();
    sqlx::query("INSERT INTO inventory (session_id, configuration) VALUES ('s1', $1)")
        .bind(crate::test_support::open_inventory(4))
        .execute(&db)
        .await
        .unwrap();

    // A recently expired hold still has a valid replay key.
    sqlx::query(
        "INSERT INTO holds (session_id, customer_id, request_key, expires_at, seat_ids, response)
         SELECT 's1', 'c1', k, created + interval '10 minutes', seats,
                jsonb_build_object('createdAt', created)
         FROM (VALUES
           ('active', now() - interval '1 minute', ARRAY['seat-01','seat-02']),
           ('recent', now() - interval '1 hour', ARRAY['seat-03']),
           ('old', now() - interval '48 hours', ARRAY['seat-04'])
         ) AS fixtures(k, created, seats)",
    )
    .execute(&db)
    .await
    .unwrap();

    migrations.run_to(2, &db).await.unwrap();

    // Act
    let claims: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT c.seat_id, h.request_key, c.expires_at = h.expires_at
         FROM seat_claims c JOIN holds h ON h.id = c.hold_id
         ORDER BY c.seat_id",
    )
    .fetch_all(&db)
    .await
    .unwrap();

    // Assert
    assert_eq!(
        claims,
        vec![
            ("seat-01".into(), "active".into(), true),
            ("seat-02".into(), "active".into(), true)
        ]
    );

    migrations.run_to(3, &db).await.unwrap();
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT i.request_key FROM hold_idempotency i JOIN holds h ON i.hold_id = h.id
         WHERE i.customer_id = h.customer_id AND i.session_id = h.session_id
           AND i.request_key = h.request_key
           AND i.expires_at = (h.response ->> 'createdAt')::timestamptz + interval '24 hours'
         ORDER BY i.request_key",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(keys, ["active", "recent"]);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM hold_idempotency")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 2);

    // Seed two historical orders before the order replay table exists.
    sqlx::query(
        "INSERT INTO orders (hold_id, customer_id, request_key, response)
         SELECT id, customer_id, 'order-' || request_key, response
         FROM holds WHERE request_key IN ('recent', 'old')",
    )
    .execute(&db)
    .await
    .unwrap();
    migrations.run_to(4, &db).await.unwrap();
    let rows: Vec<(String, bool)> = sqlx::query_as(
        "SELECT i.request_key, i.order_id = o.id AND i.customer_id = o.customer_id
            AND i.expires_at = (o.response ->> 'createdAt')::timestamptz + interval '24 hours'
         FROM order_idempotency i LEFT JOIN orders o ON i.request_key = o.request_key",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(rows, vec![("order-recent".into(), true)]);
    let counts: (i64, i64) =
        sqlx::query_as("SELECT (SELECT count(*) FROM holds), (SELECT count(*) FROM orders)")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(counts, (3, 2));
}
