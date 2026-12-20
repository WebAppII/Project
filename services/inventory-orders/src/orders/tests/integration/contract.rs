//! Order HTTP contracts exercised in process through Tower's oneshot (L21, Lab03).
//! Database-backed scenarios use PostgreSQL through Testcontainers (L22).

use crate::test_support::{
    Client, HOLD_KEY, ORDER_KEY, client, database, json_of, open_inventory, seat,
    unreachable_database,
};
use axum::{
    http::{StatusCode, header},
    response::Response,
};
use serde_json::{Value, json};

const SECOND_HOLD_KEY: &str = "33333333-3333-4333-8333-333333333333";
const SECOND_ORDER_KEY: &str = "44444444-4444-4444-8444-444444444444";

async fn provision(client: &Client) {
    let response = client.provision("s1", open_inventory(2)).await;
    assert_eq!(response.status(), StatusCode::CREATED);
}

async fn create_hold(client: &Client, number: usize, key: &str) -> String {
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(key),
            Some(json!({"seatIds": [seat(number)]})),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    json_of(response).await["holdId"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn post_order(client: &Client, key: Option<&str>, body: Value) -> Response {
    client
        .send("POST", "/orders", Some(&client.customer), key, Some(body))
        .await
}

async fn create_order(client: &Client, hold_id: &str) -> Value {
    let response = post_order(client, Some(ORDER_KEY), json!({"holdId": hold_id})).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let location = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();
    let order = json_of(response).await;
    let id = order["orderId"].as_str().unwrap();
    assert_eq!(location, format!("/orders/{id}"));
    assert_eq!(order["state"], "PENDING_PAYMENT");
    order
}

async fn assert_problem(response: Response, status: StatusCode, code: &str) {
    assert_eq!(response.status(), status);
    assert_eq!(json_of(response).await["code"], code);
}

// -----------------------------------------------------------------------------
// Request binding and validation (L12, L16)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn a_missing_hold_id_answers_400() {
    let client = client(unreachable_database()).await;

    let response = post_order(&client, Some(ORDER_KEY), json!({})).await;

    assert_problem(response, StatusCode::BAD_REQUEST, "malformed_request").await;
}

#[tokio::test]
async fn an_unknown_order_field_answers_400() {
    let client = client(unreachable_database()).await;

    let response = post_order(
        &client,
        Some(ORDER_KEY),
        json!({"holdId": "hold_1", "extra": true}),
    )
    .await;

    assert_problem(response, StatusCode::BAD_REQUEST, "malformed_request").await;
}

#[tokio::test]
async fn a_missing_idempotency_key_answers_400() {
    let client = client(unreachable_database()).await;

    let response = post_order(&client, None, json!({"holdId": "hold_1"})).await;

    assert_problem(response, StatusCode::BAD_REQUEST, "invalid_idempotency_key").await;
}

#[tokio::test]
async fn an_invalid_idempotency_key_answers_400() {
    let client = client(unreachable_database()).await;

    let response = post_order(&client, Some("not-a-uuid"), json!({"holdId": "hold_1"})).await;

    assert_problem(response, StatusCode::BAD_REQUEST, "invalid_idempotency_key").await;
}

#[tokio::test]
async fn an_oversized_order_body_answers_413() {
    let client = client(unreachable_database()).await;

    let response = post_order(
        &client,
        Some(ORDER_KEY),
        json!({"holdId": "x".repeat(8 * 1024)}),
    )
    .await;

    assert_problem(response, StatusCode::PAYLOAD_TOO_LARGE, "content_too_large").await;
}

// -----------------------------------------------------------------------------
// Order creation and idempotency (L11, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_answers_201_and_converts_its_hold() {
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;

    create_order(&client, &hold_id).await;

    let converted = client
        .get(&format!("/holds/{hold_id}"), Some(&client.customer))
        .await;
    assert_eq!(converted.status(), StatusCode::OK);
    assert_eq!(json_of(converted).await["state"], "CONVERTED");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_unknown_hold_answers_404() {
    let (_container, db) = database().await;
    let client = client(db).await;

    let response = post_order(&client, Some(ORDER_KEY), json!({"holdId": "hold_1"})).await;

    assert_problem(response, StatusCode::NOT_FOUND, "hold_not_found").await;
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_converted_hold_with_a_new_key_answers_409() {
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    create_order(&client, &hold_id).await;

    // A new key forces a new attempt to convert the same hold (L11).
    let response = post_order(&client, Some(SECOND_ORDER_KEY), json!({"holdId": hold_id})).await;

    assert_problem(response, StatusCode::CONFLICT, "hold_inactive").await;
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn reusing_an_order_key_for_a_different_hold_answers_422() {
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let first = create_hold(&client, 1, HOLD_KEY).await;
    let second = create_hold(&client, 2, SECOND_HOLD_KEY).await;
    create_order(&client, &first).await;

    let response = post_order(&client, Some(ORDER_KEY), json!({"holdId": second})).await;

    assert_problem(
        response,
        StatusCode::UNPROCESSABLE_ENTITY,
        "idempotency_key_reused",
    )
    .await;
}

// -----------------------------------------------------------------------------
// Request correlation and replay (L11, L25)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn replay_keeps_the_original_payment_task_correlation_id() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    let (_container, db) = database().await;
    let client = client(db.clone()).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;

    // Two HTTP requests, one business operation (L11, L25).
    let mut orders = Vec::new();
    for request_id in ["first-request", "retry-request"] {
        let request = Request::post("/orders")
            .header("authorization", format!("Bearer {}", client.customer))
            .header("content-type", "application/json")
            .header("idempotency-key", ORDER_KEY)
            .header("x-request-id", request_id)
            .body(Body::from(json!({"holdId": hold_id}).to_string()))
            .unwrap();
        let response = client.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(response.headers()["x-request-id"], request_id);
        orders.push(json_of(response).await);
    }
    assert_eq!(orders[0], orders[1]);
    let tasks: Vec<(i64, String)> =
        sqlx::query_as("SELECT order_id, correlation_id FROM start_payment_tasks")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(orders[0]["orderId"], format!("ord_{}", tasks[0].0));
    assert_eq!(tasks[0].1, "first-request");
}

// -----------------------------------------------------------------------------
// Ownership and role-based authorisation (L24)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn another_customers_hold_answers_404() {
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;

    let response = client
        .send(
            "POST",
            "/orders",
            Some(&client.other_customer),
            Some(ORDER_KEY),
            Some(json!({"holdId": hold_id})),
        )
        .await;

    assert_problem(response, StatusCode::NOT_FOUND, "hold_not_found").await;
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn customers_can_only_read_their_own_orders() {
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    let order = create_order(&client, &hold_id).await;
    let uri = format!("/orders/{}", order["orderId"].as_str().unwrap());

    let own = client.get(&uri, Some(&client.customer)).await;
    let foreign = client.get(&uri, Some(&client.other_customer)).await;

    assert_eq!(own.status(), StatusCode::OK);
    assert_eq!(own.headers()[header::ETAG], "\"1\"");
    assert_eq!(own.headers()[header::CACHE_CONTROL], "no-store");
    let body = json_of(own).await;
    assert_eq!(body["orderId"], order["orderId"]);
    assert_eq!(body["holdId"], hold_id);
    assert_eq!(body["state"], "PENDING_PAYMENT");
    assert_problem(foreign, StatusCode::NOT_FOUND, "order_not_found").await;
}

#[tokio::test]
async fn administrator_role_alone_cannot_create_orders() {
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::admin_token();

    let response = client
        .send(
            "POST",
            "/orders",
            Some(&token),
            Some(ORDER_KEY),
            Some(json!({"holdId": "hold_1"})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_of(response).await["code"], "forbidden");
}

#[tokio::test]
async fn administrator_passes_the_role_check_before_order_id_parsing() {
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::admin_token();

    let response = client.get("/orders/invalid", Some(&token)).await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "order_not_found");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn administrator_can_read_another_customers_order() {
    let (_container, db) = database().await;
    let client = client(db).await;

    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    let order = create_order(&client, &hold_id).await;
    let uri = format!("/orders/{}", order["orderId"].as_str().unwrap());
    let owner = client.get(&uri, Some(&client.customer)).await;
    assert_eq!(owner.status(), StatusCode::OK);
    let token = crate::auth::tests::admin_token();

    let response = client.get(&uri, Some(&token)).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["etag"], owner.headers()["etag"]);
    assert_eq!(json_of(response).await, json_of(owner).await);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn administrator_gets_404_for_a_missing_order() {
    let (_container, db) = database().await;
    let client = client(db).await;
    let token = crate::auth::tests::admin_token();

    let response = client.get("/orders/ord_1", Some(&token)).await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "order_not_found");
}

/// A conditional GET still enforces ownership before checking the ETag (L11, L24).
#[tokio::test]
#[ignore = "requires Docker"]
async fn conditional_order_reads_respect_visibility_and_version() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    let order = create_order(&client, &hold_id).await;
    let uri = format!("/orders/{}", order["orderId"].as_str().unwrap());

    let read = |token: &str, tag: &str| {
        let request = Request::get(uri.as_str())
            .header("authorization", format!("Bearer {token}"))
            .header("if-none-match", tag)
            .body(Body::empty())
            .unwrap();
        client.app.clone().oneshot(request)
    };
    let current = read(&client.customer, "\"0\"").await.unwrap();
    assert_eq!(current.status(), StatusCode::OK);
    assert_eq!(current.headers()["etag"], "\"1\"");
    let tag = current.headers()["etag"].to_str().unwrap();
    let same = read(&client.customer, tag).await.unwrap();
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(same.headers()["etag"], tag);
    assert_eq!(same.headers()["cache-control"], "no-store");
    assert!(
        axum::body::to_bytes(same.into_body(), 0)
            .await
            .unwrap()
            .is_empty()
    );
    let hidden = read(&client.other_customer, tag).await.unwrap();
    assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
    assert!(!hidden.headers().contains_key("etag"));
}
