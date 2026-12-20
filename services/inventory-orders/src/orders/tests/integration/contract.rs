//! Orders HTTP contracts via oneshot (L21, Lab03 contract_tests).
use crate::test_support::{
    ORDER_KEY, client, database, json_of, open_inventory, seat, unreachable_database,
};
use axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_order_answers_201_and_converts_its_hold() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;
    let hold = json_of(client.hold("s1", &seat(1)).await).await;
    let hold_id = hold["holdId"].as_str().unwrap();

    let response = client
        .send(
            "POST",
            "/orders",
            Some(&client.customer),
            Some(ORDER_KEY),
            Some(json!({"holdId": hold_id})),
        )
        .await;
    let converted = json_of(
        client
            .get(&format!("/holds/{hold_id}"), Some(&client.customer))
            .await,
    )
    .await;

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(converted["state"], "CONVERTED");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn customers_can_only_read_their_own_orders() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;
    let hold = json_of(client.hold("s1", &seat(1)).await).await;
    let order = json_of(
        client
            .send(
                "POST",
                "/orders",
                Some(&client.customer),
                Some(ORDER_KEY),
                Some(json!({"holdId": hold["holdId"]})),
            )
            .await,
    )
    .await;
    let uri = format!("/orders/{}", order["orderId"].as_str().unwrap());

    let own = client.get(&uri, Some(&client.customer)).await;
    let foreign = client.get(&uri, Some(&client.other_customer)).await;

    assert_eq!(own.status(), StatusCode::OK);
    assert_eq!(own.headers()["etag"], "\"1\"");
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(foreign).await["code"], "order_not_found");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn replay_keeps_the_original_payment_task_correlation_id() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    let (_container, db) = database().await;
    let client = client(db.clone()).await;
    client.provision("s1", open_inventory(2)).await;
    let hold = json_of(client.hold("s1", &seat(1)).await).await;

    // Two HTTP requests, one business operation (L11, L25).
    let mut orders = Vec::new();
    for request_id in ["first-request", "retry-request"] {
        let request = Request::post("/orders")
            .header("authorization", format!("Bearer {}", client.customer))
            .header("content-type", "application/json")
            .header("idempotency-key", ORDER_KEY)
            .header("x-request-id", request_id)
            .body(Body::from(json!({"holdId": hold["holdId"]}).to_string()))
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
// Administrator access (L21, L22, L24)
// -----------------------------------------------------------------------------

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
    let provisioned = client.provision("s1", open_inventory(2)).await;
    assert_eq!(provisioned.status(), StatusCode::CREATED);
    let held = client.hold("s1", &seat(1)).await;
    assert_eq!(held.status(), StatusCode::CREATED);
    let hold = json_of(held).await;
    let created = client
        .send(
            "POST",
            "/orders",
            Some(&client.customer),
            Some(ORDER_KEY),
            Some(json!({"holdId": hold["holdId"]})),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let uri = created.headers()["location"].to_str().unwrap();
    let owner = client.get(uri, Some(&client.customer)).await;
    assert_eq!(owner.status(), StatusCode::OK);
    let token = crate::auth::tests::admin_token();

    let response = client.get(uri, Some(&token)).await;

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
