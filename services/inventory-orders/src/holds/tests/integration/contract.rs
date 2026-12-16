//! Holds HTTP contracts via oneshot (L21, Lab03 contract_tests).
use crate::test_support::{
    HOLD_KEY, client, database, json_of, open_inventory, seat, unreachable_database,
};
use axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn a_hold_body_with_an_unknown_field_answers_400() {
    let client = client(unreachable_database()).await;

    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": ["seat-01"], "note": "x"})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "malformed_request");
}

#[tokio::test]
async fn a_hold_reports_multiple_seat_id_violations() {
    let client = client(unreachable_database()).await;

    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": ["", "seat-01", "seat-01"]})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
    assert_eq!(problem["code"], "validation_failed");
    assert_eq!(problem["errors"].as_array().unwrap().len(), 2);
    assert_eq!(problem["errors"][0]["field"], "seatIds[0]");
    assert_eq!(problem["errors"][1]["field"], "seatIds[2]");
}

#[tokio::test]
async fn an_empty_hold_basket_answers_422() {
    let client = client(unreachable_database()).await;

    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": []})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
    assert_eq!(problem["code"], "validation_failed");
    assert_eq!(
        problem["errors"],
        json!([{
            "field": "seatIds",
            "code": "invalid_value",
            "detail": "must contain 1 to 10 seat IDs"
        }])
    );
}

#[tokio::test]
async fn a_hold_body_over_the_size_limit_answers_413() {
    let client = client(unreachable_database()).await;
    let large_seat_id = "x".repeat(8 * 1024);

    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": [large_seat_id]})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_of(response).await["code"], "content_too_large");
}

#[tokio::test]
async fn a_hold_with_an_idempotency_key_that_is_not_a_uuid_answers_400() {
    let client = client(unreachable_database()).await;

    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some("not-a-uuid"),
            Some(json!({"seatIds": ["seat-01"]})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_answers_201_and_shows_its_seat_as_held() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;

    let response = client.hold("s1", &seat(1)).await;
    let seat_map = json_of(client.get("/sessions/s1/seats", None).await).await;

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(seat_map["items"][0]["status"], "HELD");
    assert_eq!(seat_map["items"][1]["status"], "FREE");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_retried_with_the_same_key_returns_the_same_hold() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;
    let first = json_of(client.hold("s1", &seat(1)).await).await;

    // The idempotency key lets this POST replay the original 201 and body (L11).
    let retry = client.hold("s1", &seat(1)).await;

    assert_eq!(retry.status(), StatusCode::CREATED);
    assert_eq!(json_of(retry).await, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_is_visible_only_to_its_customer() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;
    let hold = json_of(client.hold("s1", &seat(1)).await).await;
    let uri = format!("/holds/{}", hold["holdId"].as_str().unwrap());

    let own = client.get(&uri, Some(&client.customer)).await;
    let foreign = client.get(&uri, Some(&client.other_customer)).await;

    assert_eq!(own.status(), StatusCode::OK);
    assert_eq!(own.headers()["etag"], "\"1\"");
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_hold_is_returned_with_its_current_state_and_etag() {
    let (_container, db) = database().await;
    let client = client(db.clone()).await;
    client.provision("s1", open_inventory(2)).await;

    let created = client.hold("s1", &seat(1)).await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = json_of(created).await;
    let hold_id = crate::test_support::hold_number(&created);

    // Expire the hold while preserving its original creation response.
    sqlx::query(
        "UPDATE holds
         SET expires_at = clock_timestamp() - interval '1 second'
         WHERE id = $1",
    )
    .bind(hold_id)
    .execute(&db)
    .await
    .unwrap();

    let uri = format!("/holds/hold_{hold_id}");
    let response = client.get(&uri, Some(&client.customer)).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["etag"], "\"2\"");
    let hold = json_of(response).await;
    assert_eq!(hold["state"], "EXPIRED");
    assert_eq!(hold["version"], json!(2));
}
