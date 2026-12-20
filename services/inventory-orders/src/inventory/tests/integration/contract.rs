//! Inventory HTTP contracts via oneshot (L21, Lab03 contract_tests).
use crate::test_support::{client, database, json_of, open_inventory, unreachable_database};
use axum::http::StatusCode;
use serde_json::{Value, json};

#[tokio::test]
async fn an_inventory_configuration_that_cannot_be_bound_answers_400() {
    let client = client(unreachable_database()).await;
    let mut unknown_field = open_inventory(1);
    unknown_field["note"] = json!("x");
    let mut wrong_type = open_inventory(1);
    wrong_type["configurationVersion"] = json!("one");

    for body in [json!({}), unknown_field, wrong_type] {
        let response = client.provision("s1", body).await;

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(json_of(response).await["code"], "malformed_request");
    }
}

#[tokio::test]
async fn an_invalid_inventory_configuration_answers_422_listing_every_invalid_field() {
    let client = client(unreachable_database()).await;
    let mut invalid = open_inventory(1);
    invalid["configurationVersion"] = json!(0);
    invalid["seats"][0]["unitPrice"]["currency"] = json!("USD");

    let response = client.provision("s1", invalid).await;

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

#[tokio::test]
async fn a_seat_map_limit_that_is_not_a_number_answers_400() {
    let client = client(unreachable_database()).await;

    let response = client.get("/sessions/s1/seats?limit=invalid", None).await;

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_seat_map_limit_below_one_answers_422() {
    let client = client(unreachable_database()).await;

    let response = client.get("/sessions/s1/seats?limit=0", None).await;

    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// ------------------------------------------------------------ provisioning on PostgreSQL

#[tokio::test]
#[ignore = "requires Docker"]
async fn provisioning_a_session_answers_201_with_the_seat_map_location() {
    let (_container, db) = database().await;
    let client = client(db).await;

    let response = client.provision("s1", open_inventory(2)).await;

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()["location"], "/sessions/s1/seats");
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_identical_provisioning_retry_answers_200() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;

    // Repeating the same PUT keeps the inventory unchanged.
    // The first request returns 201 and the retry returns 200 (L11).
    let retry = client.provision("s1", open_inventory(2)).await;

    assert_eq!(retry.status(), StatusCode::OK);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn a_different_configuration_for_a_provisioned_session_answers_409() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;
    let mut different = open_inventory(2);
    different["eventId"] = json!("different-event");

    let response = client.provision("s1", different).await;

    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn provisioning_answers_404_when_no_inventory_row_is_written() {
    let (_container, db) = database().await;

    // Skip the insert in this test database so the follow-up lookup finds no row.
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
    let response = client.provision("s1", open_inventory(2)).await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(json_of(response).await["code"], "inventory_not_found");
}

// ------------------------------------------------------------ seat map on PostgreSQL

#[tokio::test]
#[ignore = "requires Docker"]
async fn the_seat_map_of_an_unknown_session_answers_404() {
    let (_container, db) = database().await;
    let client = client(db).await;

    let response = client.get("/sessions/missing/seats", None).await;

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn an_invalid_pagination_cursor_answers_400() {
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;

    // Invalid Base64, non-UTF-8 bytes, and text in an unsupported cursor format.
    for cursor in ["not-valid", "_w", "YWJj"] {
        let response = client
            .get(&format!("/sessions/s1/seats?cursor={cursor}"), None)
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{cursor}");
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn legacy_seat_cursors_work_up_to_the_end_of_the_map() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;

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
    }
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn seat_cursors_require_an_existing_anchor_in_the_requested_sector() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;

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
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(2)).await;

    let first = json_of(
        client
            .get("/sessions/s1/seats?limit=1&sector=Main", None)
            .await,
    )
    .await;
    let cursor = first["nextCursor"].as_str().unwrap();
    let second = json_of(
        client
            .get(&format!("/sessions/s1/seats?limit=1&cursor={cursor}"), None)
            .await,
    )
    .await;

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
    let (_container, db) = database().await;
    let client = client(db).await;
    client.provision("s1", open_inventory(5)).await;

    // Walking all pages must produce the same ordered list (L21).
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

/// Independent nested violations share one response (L16, L21).
#[tokio::test]
async fn provisioning_reports_invalid_amount_currency_and_nested_fields_together() {
    let client = client(unreachable_database()).await;
    let mut config = open_inventory(2);
    config["eventId"] = json!("");
    config["seats"][1]["priceTierId"] = json!("");
    config["seats"][1]["unitPrice"] = json!({"amount":"12.0","currency":"USD"});

    let response = client.provision("s1", config).await;

    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let problem = json_of(response).await;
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
