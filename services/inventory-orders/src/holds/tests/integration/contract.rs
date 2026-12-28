//! HTTP contract tests for hold creation, lookup and authorisation (L21, L24).
//!
//! Requests run in process through Tower's oneshot (L21, Lab03).
//! Database-backed scenarios use PostgreSQL through Testcontainers (L22).

use crate::test_support::{
    HOLD_KEY, client, closed_inventory, database, json_of, open_inventory, seat,
    unreachable_database,
};
use axum::http::{StatusCode, header};
use serde_json::json;

// -----------------------------------------------------------------------------
// Request binding and validation (L12, L16)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn a_hold_body_with_an_unknown_field_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": ["seat-01"], "note": "x"})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "malformed_request");
}

#[tokio::test]
async fn a_hold_reports_multiple_seat_id_violations() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": ["", "seat-01", "seat-01"]})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
    assert_eq!(problem["code"], "validation_failed");
    assert_eq!(problem["errors"].as_array().unwrap().len(), 2);
    assert_eq!(problem["errors"][0]["field"], "seatIds[0]");
    assert_eq!(problem["errors"][1]["field"], "seatIds[2]");
}

#[tokio::test]
async fn an_empty_hold_basket_answers_422() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": []})),
        )
        .await;

    // Assert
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
    // Arrange
    let client = client(unreachable_database()).await;
    let large_seat_id = "x".repeat(8 * 1024);

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": [large_seat_id]})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_of(response).await["code"], "content_too_large");
}

#[tokio::test]
async fn eleven_distinct_seats_exceed_the_hold_limit() {
    // Arrange
    let client = client(unreachable_database()).await;
    let ids: Vec<_> = (1..=11).map(seat).collect();

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some(HOLD_KEY),
            Some(json!({"seatIds": ids})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
    assert_eq!(problem["code"], "validation_failed");
    assert_eq!(problem["errors"][0]["field"], "seatIds");
    assert_eq!(problem["errors"][0]["code"], "invalid_value");
}

// -----------------------------------------------------------------------------
// Hold creation and idempotency (L11, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn a_hold_with_an_idempotency_key_that_is_not_a_uuid_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            Some("not-a-uuid"),
            Some(json!({"seatIds": ["seat-01"]})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "invalid_idempotency_key");
}

#[tokio::test]
async fn a_missing_idempotency_key_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.customer),
            None,
            Some(json!({"seatIds": [seat(1)]})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "invalid_idempotency_key");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_answers_201_and_shows_its_seat_as_held() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let location = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();
    let hold = json_of(response).await;
    assert_eq!(
        location,
        format!("/holds/{}", hold["holdId"].as_str().unwrap())
    );

    let response = client.get("/sessions/s1/seats", None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let seat_map = json_of(response).await;
    assert_eq!(seat_map["items"][0]["status"], "HELD");
    assert_eq!(seat_map["items"][1]["status"], "FREE");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_retried_with_the_same_key_returns_the_same_hold() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);
    let first = client.hold("s1", &seat(1)).await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let location = first.headers()[header::LOCATION].clone();
    let first = json_of(first).await;

    // The idempotency key lets this POST replay the original 201 and body (L11).
    let retry = client.hold("s1", &seat(1)).await;

    assert_eq!(retry.status(), StatusCode::CREATED);
    assert_eq!(retry.headers()[header::LOCATION], location);
    assert_eq!(json_of(retry).await, first);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn reusing_the_same_key_for_different_seats_answers_422() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);
    let first = client.hold("s1", &seat(1)).await;
    assert_eq!(first.status(), StatusCode::CREATED);

    // The test client reuses HOLD_KEY for both requests (L11).
    let response = client.hold("s1", &seat(2)).await;

    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(json_of(response).await["code"], "idempotency_key_reused");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_seat_reserved_by_another_customer_answers_409() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);
    let first = client.hold("s1", &seat(1)).await;
    assert_eq!(first.status(), StatusCode::CREATED);

    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.other_customer),
            Some("33333333-3333-4333-8333-333333333333"),
            Some(json!({"seatIds": [seat(1)]})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(json_of(response).await["code"], "seat_already_reserved");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_after_sales_close_answers_410() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", closed_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;

    assert_eq!(response.status(), StatusCode::GONE);
    assert_eq!(json_of(response).await["code"], "sales_closed");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_hold_without_session_inventory_answers_404() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let response = client.hold("missing", &seat(1)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "inventory_not_found");
}

// -----------------------------------------------------------------------------
// Hold lookup, expiry and ETags (L11, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_expired_hold_is_returned_with_its_current_state_and_etag() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db.clone()).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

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

// -----------------------------------------------------------------------------
// Ownership and role-based authorisation (L24)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn customers_can_only_read_their_own_holds() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);
    let created = client.hold("s1", &seat(1)).await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let hold = json_of(created).await;
    let uri = format!("/holds/{}", hold["holdId"].as_str().unwrap());

    let own = client.get(&uri, Some(&client.customer)).await;
    let foreign = client.get(&uri, Some(&client.other_customer)).await;

    assert_eq!(own.status(), StatusCode::OK);
    assert_eq!(own.headers()["etag"], "\"1\"");
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(foreign).await["code"], "hold_not_found");
}

#[tokio::test]
async fn administrator_role_alone_does_not_allow_hold_creation() {
    // Arrange
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::admin_token();

    // Act
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&token),
            Some(HOLD_KEY),
            Some(json!({"seatIds": ["seat-01"]})),
        )
        .await;

    // Assert
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(json_of(response).await["code"], "forbidden");
}

#[tokio::test]
async fn administrator_reaches_hold_lookup_for_an_invalid_id() {
    // Arrange
    let client = client(unreachable_database()).await;
    let token = crate::auth::tests::admin_token();

    // Act
    let response = client.get("/holds/invalid", Some(&token)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "hold_not_found");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn administrator_can_read_another_customers_hold() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let actual = client.provision("s1", open_inventory(2)).await.status();

    // Assert
    assert_eq!(actual, StatusCode::CREATED);
    let created = client.hold("s1", &seat(1)).await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let hold = json_of(created).await;
    let uri = format!("/holds/{}", hold["holdId"].as_str().unwrap());
    let token = crate::auth::tests::admin_token();

    let response = client.get(&uri, Some(&token)).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["etag"], "\"1\"");
    assert_eq!(json_of(response).await, hold);
}

/// A conditional GET still enforces ownership before checking the ETag (L11, L24).
#[tokio::test]
#[ignore = "requires Docker"]
async fn conditional_hold_reads_respect_visibility_and_version() {
    // Arrange
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);
    let created = client.hold("s1", &seat(1)).await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let hold = json_of(created).await;
    let uri = format!("/holds/{}", hold["holdId"].as_str().unwrap());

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

// -----------------------------------------------------------------------------
// Hold release (L11, L21, L22, L24)
// -----------------------------------------------------------------------------

/// Releasing an active hold frees its seats and updates its representation.
#[tokio::test]
#[ignore = "requires Docker"]
async fn releasing_an_active_hold_frees_its_seats() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let response = client
        .send("DELETE", &path, Some(&client.customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");

    let response = client.get(&path, Some(&client.customer)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::ETAG], "\"2\"");

    let hold = json_of(response).await;
    assert_eq!(hold["state"], "RELEASED");

    let response = client.get("/sessions/s1/seats", None).await;
    let seats = json_of(response).await;

    assert_eq!(seats["items"][0]["status"], "FREE");
}

/// Repeated releases must not remove a subsequent customer's reservation.
#[tokio::test]
#[ignore = "requires Docker"]
async fn repeated_release_preserves_new_seat_claims() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let response = client
        .send("DELETE", &path, Some(&client.customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    // Another customer reserves the same seat.
    let response = client
        .send(
            "POST",
            "/sessions/s1/holds",
            Some(&client.other_customer),
            Some("33333333-3333-4333-8333-333333333333"),
            Some(json!({"seatIds": [seat(1)]})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::CREATED);

    // Retrying the original release must preserve the new claim.
    let response = client
        .send("DELETE", &path, Some(&client.customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = client.get("/sessions/s1/seats", None).await;
    let seats = json_of(response).await;

    assert_eq!(seats["items"][0]["status"], "HELD");
}

/// A customer cannot release another customer's hold (L24).
#[tokio::test]
#[ignore = "requires Docker"]
async fn releasing_another_customers_hold_answers_404() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let response = client
        .send("DELETE", &path, Some(&client.other_customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let response = client.get(&path, Some(&client.customer)).await;
    let hold = json_of(response).await;

    assert_eq!(hold["state"], "ACTIVE");
}

/// A converted hold cannot release seats assigned to an order (L16, L19).
#[tokio::test]
#[ignore = "requires Docker"]
async fn releasing_a_converted_hold_answers_409() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let hold = json_of(response).await;

    let response = client
        .send(
            "POST",
            "/orders",
            Some(&client.customer),
            Some(crate::test_support::ORDER_KEY),
            Some(json!({"holdId": hold["holdId"]})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::CREATED);

    let response = client
        .send("DELETE", &path, Some(&client.customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::CONFLICT);
}

/// Releasing an expired hold is idempotent (L11).
#[tokio::test]
#[ignore = "requires Docker"]
async fn releasing_an_expired_hold_answers_204() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db.clone()).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    // Simulate expiry without waiting for the hold TTL (L22).
    sqlx::query(
        "UPDATE holds
         SET expires_at = now() - interval '1 minute'
         WHERE session_id = $1",
    )
    .bind("s1")
    .execute(&db)
    .await
    .unwrap();

    sqlx::query(
        "UPDATE seat_claims
         SET expires_at = now() - interval '1 minute'
         WHERE session_id = $1",
    )
    .bind("s1")
    .execute(&db)
    .await
    .unwrap();

    let response = client
        .send("DELETE", &path, Some(&client.customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = client.get(&path, Some(&client.customer)).await;
    let hold = json_of(response).await;

    assert_eq!(hold["state"], "EXPIRED");
}

/// A released hold cannot be converted into an order (L16, L19).
#[tokio::test]
#[ignore = "requires Docker"]
async fn creating_an_order_from_a_released_hold_answers_409() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let hold = json_of(response).await;

    let response = client
        .send("DELETE", &path, Some(&client.customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = client
        .send(
            "POST",
            "/orders",
            Some(&client.customer),
            Some(crate::test_support::ORDER_KEY),
            Some(json!({"holdId": hold["holdId"]})),
        )
        .await;

    assert_eq!(response.status(), StatusCode::CONFLICT);
}

// -----------------------------------------------------------------------------
// Conditional hold release (L11, L19, L22)
// -----------------------------------------------------------------------------

/// Send a conditional release through the complete Axum middleware stack.
async fn conditional_release(
    client: &crate::test_support::Client,
    path: &str,
    etag: &str,
) -> axum::response::Response {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    let request = Request::builder()
        .method("DELETE")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", client.customer))
        .header(header::IF_MATCH, etag)
        .body(Body::empty())
        .unwrap();

    client.app.clone().oneshot(request).await.unwrap()
}

/// A stale version must leave the hold and its seat claims unchanged.
#[tokio::test]
#[ignore = "requires Docker"]
async fn a_stale_if_match_preserves_the_active_hold() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let response = conditional_release(&client, &path, "\"99\"").await;

    assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(json_of(response).await["code"], "precondition_failed");

    let response = client.get(&path, Some(&client.customer)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::ETAG], "\"1\"");
    assert_eq!(json_of(response).await["state"], "ACTIVE");

    let response = client.get("/sessions/s1/seats", None).await;
    let seats = json_of(response).await;

    assert_eq!(seats["items"][0]["status"], "HELD");
}

/// A matching ETag permits release and becomes stale after the transition.
#[tokio::test]
#[ignore = "requires Docker"]
async fn a_matching_if_match_releases_the_hold_and_updates_its_version() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let response = client.get(&path, Some(&client.customer)).await;
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();

    let response = conditional_release(&client, &path, &etag).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);

    let response = client.get(&path, Some(&client.customer)).await;
    assert_eq!(response.headers()[header::ETAG], "\"2\"");
    assert_eq!(json_of(response).await["state"], "RELEASED");

    // The original version no longer matches the current representation.
    let response = conditional_release(&client, &path, &etag).await;
    assert_eq!(response.status(), StatusCode::PRECONDITION_FAILED);

    // Releasing without a precondition remains idempotent.
    let response = client
        .send("DELETE", &path, Some(&client.customer), None, None)
        .await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

// -----------------------------------------------------------------------------
// Concurrent release and checkout (L19, L22)
// -----------------------------------------------------------------------------

/// Concurrent release and checkout must produce exactly one successful
/// transition and preserve the consistency of the seat claims.
#[tokio::test]
#[ignore = "requires Docker"]
async fn concurrent_release_and_checkout_have_only_one_winner() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db.clone()).await;

    // Act
    let provisioned = client.provision("s1", open_inventory(1)).await;

    // Assert
    assert_eq!(provisioned.status(), StatusCode::CREATED);

    let response = client.hold("s1", &seat(1)).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let path = response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned();

    let hold = json_of(response).await;

    // Attempt both transitions concurrently.
    let release = client.send("DELETE", &path, Some(&client.customer), None, None);

    let checkout = client.send(
        "POST",
        "/orders",
        Some(&client.customer),
        Some(crate::test_support::ORDER_KEY),
        Some(json!({"holdId": hold["holdId"]})),
    );

    let (release, checkout) = tokio::join!(release, checkout);

    let response = client.get(&path, Some(&client.customer)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let current = json_of(response).await;

    let claims = crate::store::claimed_seats(&db, "s1").await.unwrap();

    match (release.status(), checkout.status()) {
        (StatusCode::NO_CONTENT, StatusCode::CONFLICT) => {
            assert_eq!(current["state"], "RELEASED");
            assert!(claims.is_empty());
        }
        (StatusCode::CONFLICT, StatusCode::CREATED) => {
            assert_eq!(current["state"], "CONVERTED");
            assert_eq!(claims, vec![seat(1)]);
        }
        (release_status, checkout_status) => {
            panic!(
                "Unexpected concurrent outcomes: \
                 release={release_status}, checkout={checkout_status}"
            );
        }
    }
}
