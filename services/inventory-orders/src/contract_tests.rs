//! The HTTP contract of the router, driven with `oneshot` (L21, Lab03 contract_tests), one behaviour
//! per test. Requests rejected before any query use a pool that never connects; the others get a PostgreSQL
//! of their own (see `test_support`).

use crate::test_support::{database, open_inventory, seat, unreachable_database};
use crate::{router, App};
use axum::{
    body::{to_bytes, Body},
    http::{Request, Response, StatusCode},
    Router,
};
use serde_json::{json, Value};
use sqlx::PgPool;
use std::time::Duration as StdDuration;
use tower::ServiceExt;

const HOLD_KEY: &str = "11111111-1111-4111-8111-111111111111";
const ORDER_KEY: &str = "22222222-2222-4222-8222-222222222222";

/// The router over [db], with the bearer tokens of a customer, of another customer and of Catalogue.
struct Client {
    app: Router,
    customer: String,
    other_customer: String,
    provisioner: String,
}

async fn client(db: PgPool) -> Client {
    let (verifier, customer, other_customer, provisioner) =
        crate::auth::tests::router_test_credentials().await;
    Client {
        // Timeouts are tested in error.rs: here a slow container must not turn a request into a 503
        app: router(
            App { db, verifier },
            StdDuration::from_secs(30),
            &crate::config::CorsConfig::default(),
        ),
        customer,
        other_customer,
        provisioner,
    }
}

impl Client {
    async fn send(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        idempotency_key: Option<&str>,
        payload: Option<Value>,
    ) -> Response<Body> {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        if let Some(key) = idempotency_key {
            builder = builder.header("idempotency-key", key);
        }
        let body = match payload {
            Some(payload) => {
                builder = builder.header("content-type", "application/json");
                Body::from(payload.to_string())
            }
            None => Body::empty(),
        };
        self.app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn provision(&self, session: &str, configuration: Value) -> Response<Body> {
        let uri = format!("/internal/sessions/{session}/inventory");
        self.send(
            "PUT",
            &uri,
            Some(&self.provisioner),
            None,
            Some(configuration),
        )
        .await
    }

    async fn hold(&self, session: &str, seat_id: &str) -> Response<Body> {
        let uri = format!("/sessions/{session}/holds");
        let payload = json!({"seatIds": [seat_id]});
        self.send(
            "POST",
            &uri,
            Some(&self.customer),
            Some(HOLD_KEY),
            Some(payload),
        )
        .await
    }

    async fn get(&self, uri: &str, token: Option<&str>) -> Response<Body> {
        self.send("GET", uri, token, None, None).await
    }
}

async fn json_of(response: Response<Body>) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap()
}

// ------------------------------------------------------------ rejected before any query

#[tokio::test]
async fn the_health_check_answers_200() {
    let client = client(unreachable_database()).await;

    assert_eq!(client.get("/health", None).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn an_unknown_route_answers_404() {
    let client = client(unreachable_database()).await;

    assert_eq!(
        client.get("/unknown", None).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_method_the_route_does_not_support_answers_405() {
    let client = client(unreachable_database()).await;

    let response = client.send("POST", "/health", None, None, None).await;

    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}

// ------------------------------------------------------------ authorization matrix

/// Lists the routes tested with missing, invalid, and wrong-role tokens (L22).
/// Update this list when adding a protected route.
fn protected_routes(client: &Client) -> Vec<(&'static str, &'static str, String)> {
    let organiser = crate::auth::tests::organiser_token();
    vec![
        (
            "PUT",
            "/internal/sessions/s1/inventory",
            client.customer.clone(),
        ),
        ("POST", "/sessions/s1/holds", organiser.clone()),
        ("GET", "/holds/hold_1", organiser.clone()),
        ("POST", "/orders", organiser.clone()),
        ("GET", "/orders/ord_1", organiser),
    ]
}

#[tokio::test]
async fn every_protected_route_refuses_a_request_without_a_token_with_401() {
    let client = client(unreachable_database()).await;

    for (method, uri, _) in protected_routes(&client) {
        let response = client
            .send(method, uri, None, Some(HOLD_KEY), Some(json!({})))
            .await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {uri}"
        );
        assert!(
            response.headers().contains_key("www-authenticate"),
            "{method} {uri}"
        );
        assert_eq!(
            json_of(response).await["code"],
            "unauthorized",
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn a_protected_route_rejects_an_unsupported_api_version_before_authentication() {
    let client = client(unreachable_database()).await;
    let request = Request::builder()
        .uri("/holds/hold_1")
        .header("x-api-version", "2.0")
        .body(Body::empty())
        .unwrap();

    let response = client.app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(json_of(response).await["code"], "unsupported_api_version");
}

#[tokio::test]
async fn every_protected_route_refuses_an_invalid_token_with_401() {
    let client = client(unreachable_database()).await;

    for (method, uri, _) in protected_routes(&client) {
        let response = client
            .send(
                method,
                uri,
                Some("not-a-jwt"),
                Some(HOLD_KEY),
                Some(json!({})),
            )
            .await;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{method} {uri}"
        );
        assert_eq!(
            json_of(response).await["code"],
            "unauthorized",
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn every_protected_route_refuses_a_token_without_the_required_role_with_403() {
    let client = client(unreachable_database()).await;

    for (method, uri, wrong_role) in protected_routes(&client) {
        let response = client
            .send(
                method,
                uri,
                Some(&wrong_role),
                Some(HOLD_KEY),
                Some(json!({})),
            )
            .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(
            json_of(response).await["code"],
            "forbidden",
            "{method} {uri}"
        );
    }
}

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
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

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
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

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

// ------------------------------------------------------------ holds and orders on PostgreSQL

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
