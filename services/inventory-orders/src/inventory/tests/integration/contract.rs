//! Inventory HTTP contracts exercised in process with oneshot (L21, Lab03).
//! Database-backed scenarios use PostgreSQL (L22).

use crate::test_support::{client, database, json_of, open_inventory, unreachable_database};
use axum::http::StatusCode;
use serde_json::{Value, json};

// -----------------------------------------------------------------------------
// Request binding and validation (L13, L16)
// -----------------------------------------------------------------------------

#[tokio::test]
async fn an_inventory_configuration_that_cannot_be_bound_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;
    let mut unknown_field = open_inventory(1);
    unknown_field["note"] = json!("x");
    let mut wrong_type = open_inventory(1);
    wrong_type["configurationVersion"] = json!("one");

    for body in [json!({}), unknown_field, wrong_type] {
        // Act
        let response = client.provision("s1", body).await;

        // Assert
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(json_of(response).await["code"], "malformed_request");
    }
}

#[tokio::test]
async fn an_invalid_inventory_configuration_answers_422_listing_every_invalid_field() {
    // Arrange
    let client = client(unreachable_database()).await;
    let mut invalid = open_inventory(1);
    invalid["configurationVersion"] = json!(0);
    invalid["seats"][0]["unitPrice"]["currency"] = json!("USD");

    // Act
    let response = client.provision("s1", invalid).await;

    // Assert
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
    assert_eq!(problem["code"], "validation_failed");
    assert_eq!(
        problem["errors"],
        json!([
            {"field": "configurationVersion", "code": "invalid_value", "detail": "must be at least 1"},
            {"field": "seats[0].unitPrice.currency", "code": "invalid_value", "detail": "must be EUR"}
        ])
    );
}

/// Independent nested violations share one response (L16, L21).
#[tokio::test]
async fn provisioning_reports_invalid_amount_currency_and_nested_fields_together() {
    // Arrange
    let client = client(unreachable_database()).await;
    let mut config = open_inventory(2);
    config["eventId"] = json!("");
    config["seats"][1]["priceTierId"] = json!("");
    config["seats"][1]["unitPrice"] = json!({"amount":"12.0","currency":"USD"});

    // Act
    let response = client.provision("s1", config).await;

    // Assert
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
    assert_eq!(problem["code"], "validation_failed");
    assert_eq!(
        problem["errors"],
        json!([
            {"field":"eventId","code":"required","detail":"must not be empty"},
            {"field":"seats[1].priceTierId","code":"required","detail":"must not be empty"},
            {"field":"seats[1].unitPrice.amount","code":"invalid_format","detail":"must be a decimal amount with two fractional digits"},
            {"field":"seats[1].unitPrice.currency","code":"invalid_value","detail":"must be EUR"}
        ])
    );
}

#[tokio::test]
async fn a_seat_map_limit_that_is_not_a_number_answers_400() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client.get("/sessions/s1/seats?limit=invalid", None).await;

    // Assert
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "invalid_parameter");
}

#[tokio::test]
async fn a_seat_map_limit_below_one_answers_422() {
    // Arrange
    let client = client(unreachable_database()).await;

    // Act
    let response = client.get("/sessions/s1/seats?limit=0", None).await;

    // Assert
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
    assert_eq!(problem["code"], "validation_failed");
    assert_eq!(problem["errors"][0]["field"], "limit");
    assert_eq!(problem["errors"][0]["code"], "invalid_value");
}

// -----------------------------------------------------------------------------
// Inventory provisioning (L11, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn provisioning_a_session_answers_201_with_the_seat_map_location() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let response = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()["location"], "/sessions/s1/seats");
    let body = json_of(response).await;
    assert_eq!(body["sessionId"], "s1");
    assert_eq!(body["configurationVersion"], 1);
    assert_eq!(body["state"], "READY");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_identical_provisioning_retry_answers_200() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    // An identical PUT is idempotent (L11).

    let retry = client.provision("s1", open_inventory(2)).await;

    assert_eq!(retry.status(), StatusCode::OK);
    let body = json_of(retry).await;
    assert_eq!(body["sessionId"], "s1");
    assert_eq!(body["configurationVersion"], 1);
    assert_eq!(body["state"], "READY");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_different_configuration_for_a_provisioned_session_answers_409() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);
    let mut different = open_inventory(2);
    different["eventId"] = json!("different-event");

    let response = client.provision("s1", different).await;

    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert_eq!(
        json_of(response).await["code"],
        "inventory_configuration_conflict"
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn provisioning_answers_404_when_no_inventory_row_is_written() {
    // Arrange
    let (_container, db) = database().await;

    // Simulate a skipped insert so the follow-up lookup finds no row.
    sqlx::raw_sql(
        "CREATE FUNCTION skip_inventory_insert() RETURNS trigger
         LANGUAGE plpgsql AS $$ BEGIN RETURN NULL; END; $$;
         CREATE TRIGGER skip_inventory_insert
         BEFORE INSERT ON inventory
         FOR EACH ROW EXECUTE FUNCTION skip_inventory_insert();",
    )
    .execute(&db)
    .await
    .unwrap();

    let client = client(db).await;

    // Act
    let response = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "inventory_not_found");
}

// -----------------------------------------------------------------------------
// Seat availability and pagination (L18, L22)
// -----------------------------------------------------------------------------

#[tokio::test]
#[ignore = "requires Docker"]
async fn the_seat_map_of_an_unknown_session_answers_404() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let response = client.get("/sessions/missing/seats", None).await;

    // Assert
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "inventory_not_found");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn seat_map_limit_defaults_to_50_when_omitted() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(51)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    let response = client.get("/sessions/s1/seats", None).await;

    assert_eq!(response.status(), StatusCode::OK);
    let page = json_of(response).await;
    assert_eq!(page["limit"], 50);
    assert_eq!(page["items"].as_array().unwrap().len(), 50);
    assert!(
        page["nextCursor"]
            .as_str()
            .is_some_and(|cursor| !cursor.is_empty())
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn seat_map_limit_is_capped_at_100() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(101)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    let response = client.get("/sessions/s1/seats?limit=101", None).await;

    assert_eq!(response.status(), StatusCode::OK);
    let page = json_of(response).await;
    assert_eq!(page["limit"], 100);
    assert_eq!(page["items"].as_array().unwrap().len(), 100);
    assert!(
        page["nextCursor"]
            .as_str()
            .is_some_and(|cursor| !cursor.is_empty())
    );
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_invalid_pagination_cursor_answers_400() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    // Invalid Base64, non-UTF-8 bytes, and text in an unsupported cursor format.
    for cursor in ["not-valid", "_w", "YWJj"] {
        let response = client
            .get(&format!("/sessions/s1/seats?cursor={cursor}"), None)
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{cursor}");
        assert_eq!(json_of(response).await["code"], "invalid_parameter");
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn legacy_seat_cursors_work_up_to_the_end_of_the_map() {
    // Arrange
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    let cursor = URL_SAFE_NO_PAD.encode("1");
    let response = client
        .get(
            &format!("/sessions/s1/seats?sector=Main&cursor={cursor}"),
            None,
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let page = json_of(response).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["seatId"], "seat-02");
    assert_eq!(page["nextCursor"], Value::Null);

    let cursor = URL_SAFE_NO_PAD.encode("2");
    let response = client
        .get(
            &format!("/sessions/s1/seats?sector=Main&cursor={cursor}"),
            None,
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let page = json_of(response).await;
    assert_eq!(page["items"], json!([]));
    assert_eq!(page["nextCursor"], Value::Null);

    for offset in ["3", "9223372036854775808"] {
        let cursor = URL_SAFE_NO_PAD.encode(offset);
        let response = client
            .get(
                &format!("/sessions/s1/seats?sector=Main&cursor={cursor}"),
                None,
            )
            .await;
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "offset={offset}"
        );
        assert_eq!(json_of(response).await["code"], "invalid_parameter");
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn seat_cursors_require_an_existing_anchor_in_the_requested_sector() {
    // Arrange
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    for (anchor, sector) in [("missing", "Main"), ("seat-01", "Other")] {
        let cursor = URL_SAFE_NO_PAD.encode(format!("seat:{anchor}"));
        let response = client
            .get(
                &format!("/sessions/s1/seats?sector={sector}&cursor={cursor}"),
                None,
            )
            .await;
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "{anchor}/{sector}"
        );
        assert_eq!(json_of(response).await["code"], "invalid_parameter");
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn walking_the_seat_map_pages_returns_every_seat_once() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(2)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    let response = client
        .get("/sessions/s1/seats?limit=1&sector=Main", None)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let first = json_of(response).await;
    let cursor = first["nextCursor"].as_str().unwrap();
    let response = client
        .get(
            &format!("/sessions/s1/seats?limit=1&sector=Main&cursor={cursor}"),
            None,
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let second = json_of(response).await;
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert_eq!(second["items"].as_array().unwrap().len(), 1);

    assert_eq!(first["items"][0]["seatId"], "seat-01");
    assert_eq!(first["items"][0]["status"], "FREE");
    assert_eq!(first["configurationVersion"], json!(1));
    assert_eq!(
        first["items"][0]["price"],
        json!({"amount": "12.00", "currency": "EUR"})
    );
    assert_eq!(second["items"][0]["seatId"], "seat-02");
    assert_eq!(second["nextCursor"], Value::Null);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn seat_map_page_sizes_preserve_order_without_duplicates() {
    // Arrange
    let (_container, db) = database().await;
    let client = client(db).await;

    // Act
    let created = client.provision("s1", open_inventory(5)).await;

    // Assert
    assert_eq!(created.status(), StatusCode::CREATED);

    // Page size must not change the order or omit seats (L18).
    for (limit, expected_pages) in [(1, 5), (2, 3), (5, 1)] {
        let mut cursor: Option<String> = None;
        let mut seat_ids = Vec::new();

        for _ in 0..expected_pages {
            let mut path = format!("/sessions/s1/seats?sector=Main&limit={limit}");
            if let Some(cursor) = &cursor {
                path.push_str(&format!("&cursor={cursor}"));
            }

            let response = client.get(&path, None).await;
            assert_eq!(response.status(), StatusCode::OK);
            let page = json_of(response).await;
            seat_ids.extend(
                page["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| item["seatId"].as_str().unwrap().to_owned()),
            );

            cursor = page["nextCursor"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }

        assert!(cursor.is_none(), "pagination did not end for limit={limit}");
        assert_eq!(
            seat_ids,
            ["seat-01", "seat-02", "seat-03", "seat-04", "seat-05"],
            "unexpected seat order or duplicates for limit={limit}"
        );
    }
}
