//! Redis coordination, PostgreSQL fencing and recovery (L19, L22, L29).

use super::*;
use crate::test_support::{database, held_seat, hold_number, order_of, seat};
use testcontainers::{
    GenericImage,
    core::{IntoContainerPort, WaitFor},
    runners::AsyncRunner,
};

#[tokio::test]
#[ignore = "requires Docker"]
async fn stale_release_cannot_remove_a_newer_basket() {
    let server = GenericImage::new("redis", "7.4-alpine")
        .with_exposed_port(6379.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Ready to accept connections"))
        .start()
        .await
        .unwrap();
    let host = server.get_host().await.unwrap();
    let port = server.get_host_port_ipv4(6379.tcp()).await.unwrap();
    let redis = Leases::connect(&format!("redis://{host}:{port}/"))
        .await
        .unwrap();
    let mut con = redis.0.clone();
    let keys = vec![key("show", "A"), key("show", "B")];
    let end = chrono::Utc::now().timestamp_millis() + 600_000;
    assert_eq!(redis.publish(&keys, 33, end, true).await.unwrap(), 1);
    assert_eq!(redis.publish(&keys, 34, end, true).await.unwrap(), 1);
    redis.publish(&keys, 33, end, false).await.unwrap();
    assert_eq!(redis.publish(&keys, 33, end, true).await.unwrap(), 0);
    let owners: Vec<String> = redis::cmd("MGET")
        .arg(&keys)
        .query_async(&mut con)
        .await
        .unwrap();
    assert_eq!(owners, vec![format!("{:020}", 34); 2]);
    redis.publish(&keys, 34, end, false).await.unwrap();
    assert_eq!(redis.publish(&keys, 34, end, true).await.unwrap(), 0);
    let remaining: i64 = redis::cmd("EXISTS")
        .arg(&keys)
        .query_async(&mut con)
        .await
        .unwrap();
    assert_eq!(remaining, 0);

    // Recover a lost lease without extending the original deadline.
    let (_pg, db) = database().await;
    let hold = held_seat(&db).await;
    let id = hold_number(&hold);
    let k = key("session-main", &seat(1));
    redis.sync(&db, id).await.unwrap();
    let deadline: i64 = redis::cmd("PEXPIRETIME")
        .arg(&k)
        .query_async(&mut con)
        .await
        .unwrap();
    assert!(deadline > chrono::Utc::now().timestamp_millis());
    redis::cmd("DEL")
        .arg(&k)
        .query_async::<i64>(&mut con)
        .await
        .unwrap();
    redis.sync(&db, id).await.unwrap();
    assert_eq!(
        redis::cmd("PEXPIRETIME")
            .arg(&k)
            .query_async::<i64>(&mut con)
            .await
            .unwrap(),
        deadline
    );
    order_of(&db, &hold, "checkout").await.unwrap();
    redis.sync(&db, id).await.unwrap();
    assert_eq!(
        redis::cmd("EXISTS")
            .arg(&k)
            .query_async::<i64>(&mut con)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn postgres_remembers_the_fence_after_claim_removal() {
    let (_pg, db) = database().await;
    let held = held_seat(&db).await;
    let id = hold_number(&held);
    sqlx::query("DELETE FROM seat_claims WHERE hold_id=$1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let error = sqlx::query(
        "INSERT INTO seat_claims(session_id,seat_id,hold_id,expires_at)
            SELECT session_id,seat_ids[1],id,expires_at FROM holds WHERE id=$1",
    )
    .bind(id)
    .execute(&db)
    .await
    .unwrap_err();
    assert_eq!(
        error.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514")
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn http_release_removes_only_the_current_lease() {
    use crate::test_support::{HOLD_KEY, client_with_leases, open_inventory};
    use axum::http::{StatusCode, header};
    let server = GenericImage::new("redis", "7.4-alpine")
        .with_exposed_port(6379.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Ready to accept connections"))
        .start()
        .await
        .unwrap();
    let host = server.get_host().await.unwrap();
    let port = server.get_host_port_ipv4(6379.tcp()).await.unwrap();
    let redis = Leases::connect(&format!("redis://{host}:{port}/"))
        .await
        .unwrap();

    let mut con = redis.0.clone();
    let (_pg, db) = database().await;
    let c = client_with_leases(db, Some(redis)).await;
    assert_eq!(
        c.provision("s1", open_inventory(2)).await.status(),
        StatusCode::CREATED
    );
    let response = c.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let uri = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();
    let k = key("s1", &seat(1));
    let ttl = redis::cmd("PTTL")
        .arg(&k)
        .query_async::<i64>(&mut con)
        .await
        .unwrap();
    assert!((500_000..=600_000).contains(&ttl));
    assert_eq!(c.hold("s1", &seat(1)).await.status(), StatusCode::CREATED);
    let conflict = c
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&c.other_customer),
            Some(HOLD_KEY),
            Some(serde_json::json!({"seatIds":[seat(1),seat(2)]})),
        )
        .await;
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
    assert_eq!(
        redis::cmd("EXISTS")
            .arg(key("s1", &seat(2)))
            .query_async::<i64>(&mut con)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        c.send("DELETE", &uri, Some(&c.customer), None, None)
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        redis::cmd("EXISTS")
            .arg(&k)
            .query_async::<i64>(&mut con)
            .await
            .unwrap(),
        0
    );
}
#[tokio::test]
#[ignore = "requires Docker"]
async fn worker_restores_a_committed_hold_and_stops_on_shutdown() {
    let server = GenericImage::new("redis", "7.4-alpine")
        .with_exposed_port(6379.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Ready to accept connections"))
        .start()
        .await
        .unwrap();
    let host = server.get_host().await.unwrap();
    let port = server.get_host_port_ipv4(6379.tcp()).await.unwrap();
    let redis = Leases::connect(&format!("redis://{host}:{port}/"))
        .await
        .unwrap();

    let mut con = redis.0.clone();
    let (_pg, db) = database().await;
    let hold = held_seat(&db).await;
    let id = hold_number(&hold);
    let stop = tokio_util::sync::CancellationToken::new();
    let task = tokio::spawn(redis.run(db, stop.clone()));
    let k = key("session-main", &seat(1));
    let result = timeout(Duration::from_secs(12), async {
        loop {
            let owner: Option<String> = redis::cmd("GET")
                .arg(&k)
                .query_async(&mut con)
                .await
                .unwrap();
            if let Some(value) = owner {
                break value;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    stop.cancel();
    timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.unwrap(), format!("{id:020}"));
}
