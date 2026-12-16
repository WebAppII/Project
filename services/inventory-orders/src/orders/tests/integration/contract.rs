//! Orders HTTP contracts via oneshot (L21, Lab03 contract_tests).
use crate::test_support::{ORDER_KEY, client, database, json_of, open_inventory, seat};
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
async fn an_order_is_visible_only_to_its_customer() {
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
}
