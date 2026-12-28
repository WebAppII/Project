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
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = post_order(&client, Some(ORDER_KEY), json!({})).await;

    // Assert
    assert_problem(response, StatusCode::BAD_REQUEST, "malformed_request").await;
}

#[tokio::test]
async fn an_unknown_order_field_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = post_order(
        &client,
        Some(ORDER_KEY),
        json!({"holdId": "hold_1", "extra": true}),
    )
    .await;

    // Assert
    assert_problem(response, StatusCode::BAD_REQUEST, "malformed_request").await;
}

#[tokio::test]
async fn a_missing_idempotency_key_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = post_order(&client, None, json!({"holdId": "hold_1"})).await;

    // Assert
    assert_problem(response, StatusCode::BAD_REQUEST, "invalid_idempotency_key").await;
}

#[tokio::test]
async fn an_invalid_idempotency_key_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = post_order(&client, Some("not-a-uuid"), json!({"holdId": "hold_1"})).await;

    // Assert
    assert_problem(response, StatusCode::BAD_REQUEST, "invalid_idempotency_key").await;
}

#[tokio::test]
async fn an_oversized_order_body_answers_413() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = post_order(
        &client,
        Some(ORDER_KEY),
        json!({"holdId": "x".repeat(8 * 1024)}),
    )
    .await;

    // Assert
    assert_problem(response, StatusCode::PAYLOAD_TOO_LARGE, "content_too_large").await;
}

// -----------------------------------------------------------------------------
// Order creation and idempotency (L11, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_answers_201_and_converts_its_hold() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;

    create_order(&client, &hold_id).await;

    // Act
    let converted = client
        .get(&format!("/holds/{hold_id}"), Some(&client.customer))
        .await;

    // Assert
    assert_eq!(converted.status(), StatusCode::OK);
    assert_eq!(json_of(converted).await["state"], "CONVERTED");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_unknown_hold_answers_404() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let response = post_order(&client, Some(ORDER_KEY), json!({"holdId": "hold_1"})).await;

    // Assert
    assert_problem(response, StatusCode::NOT_FOUND, "hold_not_found").await;
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_converted_hold_with_a_new_key_answers_409() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    create_order(&client, &hold_id).await;

    // A new key forces a new attempt to convert the same hold (L11).

    // Act
    let response = post_order(&client, Some(SECOND_ORDER_KEY), json!({"holdId": hold_id})).await;

    // Assert
    assert_problem(response, StatusCode::CONFLICT, "hold_inactive").await;
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn reusing_an_order_key_for_a_different_hold_answers_422() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let first = create_hold(&client, 1, HOLD_KEY).await;
    let second = create_hold(&client, 2, SECOND_HOLD_KEY).await;
    create_order(&client, &first).await;

    // Act
    let response = post_order(&client, Some(ORDER_KEY), json!({"holdId": second})).await;

    // Assert
    assert_problem(
        response,
        StatusCode::UNPROCESSABLE_ENTITY,
        "idempotency_key_reused",
    )
    .await;
}

// -----------------------------------------------------------------------------
// Request correlation and replay (L11)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn replay_keeps_the_original_payment_task_correlation_id() {
    // Arrange
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    let (_container, db) = database().await;
    let client = client(db.clone()).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;

    // Two HTTP requests, one business operation (L11).
    let mut orders = Vec::new();

    // Act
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

    // Assert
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
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;

    // Act
    let response = client
        .send(
            "POST",
            "/orders",
            Some(&client.other_customer),
            Some(ORDER_KEY),
            Some(json!({"holdId": hold_id})),
        )
        .await;

    // Assert
    assert_problem(response, StatusCode::NOT_FOUND, "hold_not_found").await;
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn customers_can_only_read_their_own_orders() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;
    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    let order = create_order(&client, &hold_id).await;
    let uri = format!("/orders/{}", order["orderId"].as_str().unwrap());

    let own = client.get(&uri, Some(&client.customer)).await;

    // Act
    let foreign = client.get(&uri, Some(&client.other_customer)).await;

    // Assert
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
    // Arrange
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::admin_token();

    // Act
    let response = client
        .send(
            "POST",
            "/orders",
            Some(&token),
            Some(ORDER_KEY),
            Some(json!({"holdId": "hold_1"})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_of(response).await["code"], "forbidden");
}

#[tokio::test]
async fn administrator_passes_the_role_check_before_order_id_parsing() {
    // Arrange
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::admin_token();

    // Act
    let response = client.get("/orders/invalid", Some(&token)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "order_not_found");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn administrator_can_read_another_customers_order() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    provision(&client).await;
    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    let order = create_order(&client, &hold_id).await;
    let uri = format!("/orders/{}", order["orderId"].as_str().unwrap());

    // Act
    let owner = client.get(&uri, Some(&client.customer)).await;

    // Assert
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
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;
    let token = crate::auth::tests::admin_token();

    // Act
    let response = client.get("/orders/ord_1", Some(&token)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "order_not_found");
}

/// A conditional GET still enforces ownership before checking the ETag (L11, L24).
#[tokio::test]
#[ignore = "requires Docker"]
async fn conditional_order_reads_respect_visibility_and_version() {
    // Arrange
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

    // Act
    let current = read(&client.customer, "\"0\"").await.unwrap();

    // Assert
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

// -----------------------------------------------------------------------------
// Customer order history (L18, L24)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn invalid_history_parameters_are_rejected_before_storage() {
    // Arrange
    let c = client(unreachable_database()).await;

    for (query, expected) in [
        ("limit=0", StatusCode::UNPROCESSABLE_ENTITY),
        ("limit=x", StatusCode::BAD_REQUEST),
        ("cursor=invalid", StatusCode::BAD_REQUEST),
    ] {
        // Act
        let response = c.get(&format!("/orders?{query}"), Some(&c.customer)).await;

        // Assert
        assert_eq!(response.status(), expected);
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn history_pages_are_stable_and_scoped_to_the_customer() {
    // Arrange
    let (_container, db) = database().await;
    let c = client(db.clone()).await;
    provision(&c).await;
    let h = create_hold(&c, 1, HOLD_KEY).await;
    let first = create_order(&c, &h).await;
    let h = create_hold(&c, 2, SECOND_HOLD_KEY).await;
    let second = json_of(post_order(&c, Some(SECOND_ORDER_KEY), json!({"holdId":h})).await).await;

    // Act
    let empty = json_of(c.get("/orders", Some(&c.other_customer)).await).await;

    // Assert
    assert_eq!(empty, json!({"items":[],"nextCursor":null,"limit":50}));
    let all = json_of(c.get("/orders?limit=101", Some(&c.customer)).await).await;
    assert_eq!(all["limit"], 100);
    assert_eq!(all["items"][0]["orderId"], second["orderId"]);

    // Force a tie to exercise the secondary sort key across pages.
    sqlx::query("UPDATE orders SET response = jsonb_set(response, '{createdAt}', to_jsonb('2027-01-01T00:00:00Z'::text))").execute(&db).await.unwrap();
    let response = c.get("/orders?limit=1", Some(&c.customer)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let page = json_of(response).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["orderId"], second["orderId"]);
    let uri = format!(
        "/orders?limit=1&cursor={}",
        page["nextCursor"].as_str().unwrap()
    );
    assert_eq!(
        c.get(&uri, Some(&c.other_customer)).await.status(),
        StatusCode::BAD_REQUEST
    );
    let last = json_of(c.get(&uri, Some(&c.customer)).await).await;
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert_eq!(last["items"][0]["orderId"], first["orderId"]);
    assert!(last["nextCursor"].is_null());
}

// -----------------------------------------------------------------------------
// Ticketing order context (L21, L22, L24)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn ticketing_receives_the_order_context_for_the_correct_customer() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    provision(&client).await;

    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    let order = create_order(&client, &hold_id).await;
    let order_id = order["orderId"].as_str().unwrap();

    let token = crate::auth::tests::ticketing_token();

    let uri = format!("/internal/orders/{order_id}/ticket-context?customerId=customer-1");

    // Act
    let response = client.get(&uri, Some(&token)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");

    let body = json_of(response).await;

    // Return only the information required by Ticketing (L24).
    assert_eq!(
        body,
        json!({
            "orderId": order_id,
            "customerId": "customer-1",
            "sessionId": "s1",
            "state": "PENDING_PAYMENT",
            "expectedTicketCount": 1
        })
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn ticketing_receives_one_expected_ticket_per_order_item() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    provision(&client).await;

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({
                "seatIds": [seat(1), seat(2)]
            })),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::CREATED);

    let hold = json_of(response).await;
    let hold_id = hold["holdId"].as_str().unwrap();

    let order = create_order(&client, hold_id).await;
    let order_id = order["orderId"].as_str().unwrap();

    let token = crate::auth::tests::ticketing_token();

    let uri = format!("/internal/orders/{order_id}/ticket-context?customerId=customer-1");

    let response = client.get(&uri, Some(&token)).await;

    assert_eq!(response.status(), StatusCode::OK);

    let body = json_of(response).await;
    assert_eq!(body["expectedTicketCount"], 2);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn ticketing_cannot_read_another_customers_order_context() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    provision(&client).await;

    let hold_id = create_hold(&client, 1, HOLD_KEY).await;
    let order = create_order(&client, &hold_id).await;
    let order_id = order["orderId"].as_str().unwrap();

    let token = crate::auth::tests::ticketing_token();

    let uri = format!("/internal/orders/{order_id}/ticket-context?customerId=customer-2");

    // Act
    let response = client.get(&uri, Some(&token)).await;

    // Assert
    assert_problem(response, StatusCode::NOT_FOUND, "order_not_found").await;
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn ticketing_receives_404_for_a_missing_order() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    let token = crate::auth::tests::ticketing_token();

    // Act
    let response = client
        .get(
            "/internal/orders/ord_999/ticket-context?customerId=customer-1",
            Some(&token),
        )
        .await;

    // Assert
    assert_problem(response, StatusCode::NOT_FOUND, "order_not_found").await;
}

// -----------------------------------------------------------------------------
// Ticketing request validation and authorisation (L16, L24)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn ticket_context_requires_a_customer_identifier() {
    // Arrange
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::ticketing_token();

    // Act
    let response = client
        .get("/internal/orders/ord_1/ticket-context", Some(&token))
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn ticket_context_rejects_invalid_customer_identifiers() {
    // Arrange
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::ticketing_token();

    for customer_id in ["", "invalid%20id", "invalid!", "invalid.id"] {
        let uri = format!("/internal/orders/ord_1/ticket-context?customerId={customer_id}");

        // Act
        let response = client.get(&uri, Some(&token)).await;

        // Assert
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

        let body = json_of(response).await;

        assert_eq!(body["errors"][0]["field"], "customerId");
        assert_eq!(body["errors"][0]["code"], "invalid_value");
    }
}

#[tokio::test]
async fn ticket_context_rejects_other_services_and_user_roles() {
    // Arrange
    let client = client(unreachable_database()).await;

    let uri = "/internal/orders/ord_1/ticket-context?customerId=customer-1";

    for token in [
        client.customer.clone(),
        client.provisioner.clone(),
        crate::auth::tests::organiser_token(),
        crate::auth::tests::admin_token(),
    ] {
        // Act
        let response = client.get(uri, Some(&token)).await;

        // Assert
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
}
