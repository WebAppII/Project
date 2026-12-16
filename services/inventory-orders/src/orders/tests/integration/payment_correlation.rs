//! Exercise the M2 POST /payments boundary with a local stub (L22, L25, L30).
//! The test drives two attempts explicitly. Saga scheduling belongs to the worker.

use crate::request_id::CorrelationId;
use crate::test_support::{ORDER_KEY, client, database, json_of, open_inventory, seat};
use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, Request, StatusCode},
    routing::post,
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;
use tower::ServiceExt;

type Capture = mpsc::UnboundedSender<(HeaderMap, Value)>;

async fn payments(
    State(sender): State<Capture>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> StatusCode {
    sender.send((headers, body)).unwrap();
    StatusCode::SERVICE_UNAVAILABLE
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_payment_retry_restores_the_original_id_from_postgres() {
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
    let response = caller.app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let order = json_of(response).await;

    let (sender, mut captured) = mpsc::unbounded_channel();
    let stub = Router::new()
        .route("/payments", post(payments))
        .with_state(sender);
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
    for _ in 0..2 {
        let (stored_id, snapshot): (String, Value) = sqlx::query_as(
            "SELECT t.correlation_id, o.response FROM start_payment_tasks t
             JOIN orders o ON o.id = t.order_id WHERE o.response->>'orderId' = $1",
        )
        .bind(order["orderId"].as_str().unwrap())
        .fetch_one(&db)
        .await
        .unwrap();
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
        assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
        let (headers, body) = captured.try_recv().unwrap();
        assert_eq!(headers.get_all("x-request-id").iter().count(), 1);
        assert_eq!(headers["x-request-id"], "checkout-123");
        assert_eq!(headers["idempotency-key"], key);
        assert_eq!(headers["authorization"], "Bearer test-service-token");
        assert_eq!(body["orderId"], order["orderId"]);
        assert!(body["amount"].is_object());
        attempts.push(body);
    }
    server.abort();
    assert_eq!(attempts[0], attempts[1]);
}
