//! Payment task correlation, schema upgrades and retries against a local stub (L20, L22).
//! The retry test drives both attempts explicitly. Saga scheduling belongs to the worker.

use crate::request_id::CorrelationId;
use crate::test_support::{
    ORDER_KEY, client, database, held_seat, json_of, open_inventory, order_of, provisioned, seat,
};
use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Request, StatusCode},
    routing::post,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::sync::mpsc;
use tower::ServiceExt;

// -----------------------------------------------------------------------------
// Payment retries with a local stub (L22)
// -----------------------------------------------------------------------------

type Capture = mpsc::UnboundedSender<(HeaderMap, Value)>;

#[derive(Clone)]
struct PaymentStub {
    sender: Capture,
    first_attempt: Arc<AtomicBool>,
}

// Only the response status is simulated. The first attempt fails before creation (L22).
async fn payments(
    State(stub): State<PaymentStub>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> StatusCode {
    stub.sender.send((headers, body)).unwrap();
    if stub.first_attempt.swap(false, Ordering::Relaxed) {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::CREATED
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_payment_retry_restores_the_original_id_from_postgres() {
    // Arrange
    let (_container, db) = database().await;
    let caller = client(db.clone()).await;
    caller.provision("s1", open_inventory(2)).await;
    let hold = json_of(caller.hold("s1", &seat(1)).await).await;
    let request = Request::post("/orders")
        .header("authorization", format!("Bearer {}", caller.customer))
        .header("idempotency-key", ORDER_KEY)
        .header("x-request-id", "checkout-123")
        .header("content-type", "application/json")
        .body(Body::from(json!({"holdId": hold["holdId"]}).to_string()))
        .unwrap();

    // Act
    let response = caller.app.oneshot(request).await.unwrap();

    // Assert
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()["x-request-id"], "checkout-123");
    let order = json_of(response).await;

    let (sender, mut captured) = mpsc::unbounded_channel();
    let stub = Router::new()
        .route("/payments", post(payments))
        .with_state(PaymentStub {
            sender,
            first_attempt: Arc::new(AtomicBool::new(true)),
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/payments", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, stub).await.unwrap() });
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();

    // Fixture values only. A real worker supplies its service JWT and durable operation key.
    let key = "99999999-9999-4999-8999-999999999999";
    let mut attempts = Vec::new();
    // Reload the durable context for each attempt, including the retry.
    for expected in [StatusCode::SERVICE_UNAVAILABLE, StatusCode::CREATED] {
        let (stored_id, snapshot): (String, Value) = sqlx::query_as(
            "SELECT t.correlation_id, o.response FROM start_payment_tasks t
             JOIN orders o ON o.id = t.order_id WHERE o.response->>'orderId' = $1",
        )
        .bind(order["orderId"].as_str().unwrap())
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(stored_id, "checkout-123");
        let id = CorrelationId::parse(&stored_id).unwrap();
        let mut outgoing = http
            .post(&url)
            .bearer_auth("test-service-token")
            .header("idempotency-key", key)
            .json(&json!({
                "orderId": snapshot["orderId"],
                "customerId": snapshot["customerId"],
                "amount": snapshot["total"],
                "checkoutDeadline": "2030-01-01T00:00:00Z"
            }))
            .build()
            .unwrap();
        id.apply(outgoing.headers_mut());
        let reply = http.execute(outgoing).await.unwrap();
        assert_eq!(reply.status(), expected);
        let (headers, body) = captured.try_recv().unwrap();
        assert_eq!(headers.get_all("x-request-id").iter().count(), 1);
        assert_eq!(headers["x-request-id"], "checkout-123");
        assert_eq!(headers["idempotency-key"], key);
        assert_eq!(headers["authorization"], "Bearer test-service-token");
        assert_eq!(body["orderId"], order["orderId"]);
        assert_eq!(body["customerId"], "customer-1");
        assert_eq!(
            body["amount"],
            json!({"amount": "12.00", "currency": "EUR"})
        );
        attempts.push(body);
    }
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
    assert_eq!(attempts[0], attempts[1]);
}

// -----------------------------------------------------------------------------
// Durable payment tasks and schema upgrades (L19, L20)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_creates_exactly_one_payment_task() {
    // Arrange
    let (_container, db) = database().await;
    let held = held_seat(&db).await;

    let order_id = order_of(&db, &held, "order-key").await.unwrap();

    // order_of supplies the originating request ID to the order service.

    // Act
    let tasks: Vec<(i64, Option<String>)> =
        sqlx::query_as("SELECT order_id, correlation_id FROM start_payment_tasks")
            .fetch_all(&db)
            .await
            .unwrap();

    // Assert
    assert_eq!(
        tasks,
        vec![(order_id, Some("test-order-request".to_owned()))]
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn upgrading_preserves_tasks_without_an_original_request_id() {
    // Arrange
    let (_container, db) = crate::test_support::empty_database().await;
    let migrations = sqlx::migrate!();

    // Restore the schema before payment correlation was introduced (L20).
    migrations.run_to(6, &db).await.unwrap();

    provisioned(&db, "legacy-session", &open_inventory(1)).await;

    // Insert the hold using only columns available in version 6.
    // Current reservation queries depend on later migrations (L20).
    let hold_id: i64 = sqlx::query_scalar(
        "INSERT INTO holds (
            session_id, customer_id, request_key, expires_at, seat_ids, converted
         )
         VALUES (
            'legacy-session', 'customer-1', 'legacy-hold-key',
            now() + interval '10 minutes', ARRAY['seat-01'], true
         )
         RETURNING id",
    )
    .fetch_one(&db)
    .await
    .unwrap();

    let order_id: i64 = sqlx::query_scalar(
        "INSERT INTO orders (hold_id, customer_id, request_key)
         VALUES ($1, 'customer-1', 'legacy-key')
         RETURNING id",
    )
    .bind(hold_id)
    .fetch_one(&db)
    .await
    .unwrap();

    sqlx::query("INSERT INTO start_payment_tasks (order_id) VALUES ($1)")
        .bind(order_id)
        .execute(&db)
        .await
        .unwrap();

    // Apply subsequent migrations and verify backward compatibility.
    migrations.run(&db).await.unwrap();

    // Act
    let original: Option<String> = sqlx::query_scalar(
        "SELECT correlation_id
         FROM start_payment_tasks
         WHERE order_id = $1",
    )
    .bind(order_id)
    .fetch_one(&db)
    .await
    .unwrap();

    // Assert
    assert_eq!(original, None);
}
