//! Starts Inventory & Orders, applies database migrations, and configures the HTTP routes.

mod auth;
mod cors;
mod error;
mod http;
mod orders;
mod service;
mod store;

use axum::{
    Json, Router,
    extract::rejection::JsonRejection,
    http::HeaderMap,
    middleware::{self, from_fn_with_state},
    routing::{get, post, put},
};
use serde_json::{Value, json};
use sqlx::PgPool;
#[cfg(not(test))]
use sqlx::postgres::PgPoolOptions;
#[cfg(not(test))]
use std::net::SocketAddr;
use std::time::Duration;
use tower_http::catch_panic::CatchPanicLayer;

use crate::auth::{JwtVerifier, require_inventory_provisioner};
use crate::error::{Problem, Result};

#[derive(Clone)]
struct App {
    db: PgPool,
    verifier: JwtVerifier,
}

/// Accepts API version 1.0 or an omitted version header.
fn version(headers: &HeaderMap) -> Result<()> {
    if headers
        .get("x-api-version")
        .is_some_and(|value| value != "1.0")
    {
        return Err(Problem::new(
            &error::UNSUPPORTED_API_VERSION,
            "Supported X-API-Version is 1.0",
        ));
    }
    Ok(())
}

/// Extracts the parsed JSON body and converts Axum rejections into API errors.
fn body<T>(payload: std::result::Result<Json<T>, JsonRejection>) -> Result<T> {
    payload.map(|Json(value)| value).map_err(Problem::from)
}

/// Parses a EUR amount into integer cents with overflow checks.
fn price(value: &Value) -> Option<u64> {
    if value["currency"] != "EUR" {
        return None;
    }
    let (units, cents) = value["amount"].as_str()?.split_once('.')?;
    if (units.len() > 1 && units.starts_with('0'))
        || cents.len() != 2
        || !units
            .bytes()
            .chain(cents.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    units
        .parse::<u64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(cents.parse().ok()?)
}

/// Reports that Inventory & Orders is up for the Docker health check.
async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "UP",
        "service": "inventory-orders"
    }))
}

/// Connects to PostgreSQL, applies migrations, and starts the Axum server.
#[cfg(not(test))]
#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let port: u16 = std::env::var("PORT")
        .unwrap_or_else(|_| "8082".to_string())
        .parse()
        .expect("PORT must be a valid port number");

    let database_url = std::env::var("DATABASE_URL")?;
    // Timeout budget (L13): the caller (Catalogue) waits 5 s, so this service gives up earlier,
    // and waiting for a pooled connection takes only part of the request budget.
    let request_timeout = Duration::from_millis(env_millis("REQUEST_TIMEOUT_MS", 4000));
    let db = PgPoolOptions::new()
        .max_connections(12)
        .acquire_timeout(Duration::from_millis(env_millis(
            "DB_ACQUIRE_TIMEOUT_MS",
            3000,
        )))
        .connect(&database_url)
        .await?;

    sqlx::migrate!().run(&db).await?;

    let verifier = JwtVerifier::from_env()?;

    let app = router(App { db, verifier }, request_timeout);

    let address = SocketAddr::from(([0, 0, 0, 0], port));

    let listener = tokio::net::TcpListener::bind(address)
        .await
        .expect("Could not bind TCP listener");

    println!("Inventory & Orders listening on {address}");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(Into::into)
}

fn router(app: App, request_timeout: Duration) -> Router {
    let verifier = app.verifier.clone();

    // Apply the provisioner role check only to the internal inventory route.
    let internal_routes = Router::new()
        .route(
            "/internal/sessions/{session_id}/inventory",
            put(http::inventory::provision_session_inventory),
        )
        .route_layer(from_fn_with_state(
            verifier.clone(),
            require_inventory_provisioner,
        ));

    Router::new()
        .route("/health", get(health))
        .route("/sessions/{id}/seats", get(http::inventory::seats))
        .route("/sessions/{id}/holds", post(http::holds::hold))
        .route("/holds/{id}", get(http::holds::get_hold))
        .route("/orders", post(orders::create))
        .route("/orders/{id}", get(orders::get))
        .merge(internal_routes)
        .fallback(error::route_not_found)
        .method_not_allowed_fallback(error::method_not_allowed)
        // Layers run outside-in from the last one: problems are rendered for timeouts and panics too
        .layer(CatchPanicLayer::custom(error::panic_to_problem))
        .layer(from_fn_with_state(request_timeout, error::enforce_timeout))
        .layer(middleware::from_fn(error::render_problems))
        // Outermost, so preflights are answered before authentication and every response,
        // problem documents included, carries the CORS headers
        .layer(cors::layer_from_env().unwrap_or_else(tower_http::cors::CorsLayer::new))
        .with_state(app)
}

/// Reads a duration in milliseconds from the environment, falling back to [default].
fn env_millis(name: &str, default: u64) -> u64 {
    parse_millis(std::env::var(name).ok(), name, default)
}

fn parse_millis(value: Option<String>, name: &str, default: u64) -> u64 {
    value
        .map(|value| {
            value
                .parse()
                .unwrap_or_else(|_| panic!("{name} must be a number of milliseconds"))
        })
        .unwrap_or(default)
}

/// Completes on Ctrl+C or SIGTERM (sent by `docker compose stop`), so in-flight requests can finish
/// and their transactions commit before the process exits (L10).
#[cfg(not(test))]
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("Could not install the Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("Could not install the SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    println!("Shutdown signal received, draining in-flight requests");
}

#[cfg(test)]
mod tests {
    use super::{App, env_millis, parse_millis, price, router, version};
    use axum::{
        Router,
        body::{Body, to_bytes},
        http::{HeaderMap, HeaderValue, Request, Response, StatusCode},
    };
    use chrono::{Duration, Utc};
    use serde_json::{Value, json};
    use sqlx::{PgPool, postgres::PgPoolOptions};
    use std::time::Duration as StdDuration;
    use testcontainers::{core::IntoContainerPort, runners::AsyncRunner};
    use testcontainers_modules::postgres::Postgres;
    use tower::ServiceExt;

    async fn database() -> (testcontainers::ContainerAsync<Postgres>, PgPool) {
        let container = Postgres::default()
            .start()
            .await
            .expect("PostgreSQL test container should start");
        let host = container.get_host().await.expect("container host");
        let port = container
            .get_host_port_ipv4(5432.tcp())
            .await
            .expect("container PostgreSQL port");
        let pool = PgPoolOptions::new()
            .max_connections(12)
            .connect(&format!(
                "postgres://postgres:postgres@{host}:{port}/postgres"
            ))
            .await
            .expect("test database should accept connections");
        sqlx::migrate!()
            .run(&pool)
            .await
            .expect("database migrations should succeed");
        (container, pool)
    }

    async fn send(
        app: &Router,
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
        let body = if let Some(payload) = payload {
            builder = builder.header("content-type", "application/json");
            Body::from(payload.to_string())
        } else {
            Body::empty()
        };
        app.clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn response_json(response: Response<Body>) -> Value {
        serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap()
    }

    fn inventory_configuration() -> Value {
        let now = Utc::now();
        let closes = now + Duration::days(30);
        json!({
            "configurationVersion": 1,
            "eventId": "event-1",
            "organiserId": "organiser-1",
            "venueId": "venue-1",
            "planId": "plan-1",
            "salesOpenAt": (now - Duration::hours(1)).to_rfc3339(),
            "salesCloseAt": closes.to_rfc3339(),
            "startsAt": (closes + Duration::days(1)).to_rfc3339(),
            "seats": (1..=2).map(|index| json!({
                "seatId": format!("seat-{index:02}"),
                "sector": "Main",
                "row": "A",
                "number": index.to_string(),
                "priceTierId": "standard",
                "unitPrice": {"amount": "12.00", "currency": "EUR"}
            })).collect::<Vec<_>>()
        })
    }

    #[test]
    fn parses_eur_prices_to_cents_with_strict_validation() {
        assert_eq!(
            price(&json!({"amount":"12.34","currency":"EUR"})),
            Some(1234)
        );
        assert_eq!(price(&json!({"amount":"0.00","currency":"EUR"})), Some(0));
        assert_eq!(price(&json!({"amount":"1.00","currency":"USD"})), None);
        assert_eq!(price(&json!({"amount":12.00,"currency":"EUR"})), None);
        assert_eq!(price(&json!({"currency":"EUR"})), None);

        for amount in [
            "1",
            "01.00",
            ".00",
            "1.0",
            "1.000",
            "-1.00",
            "1.a0",
            "18446744073709551616.00",
            "184467440737095516.16",
        ] {
            assert_eq!(
                price(&json!({"amount":amount,"currency":"EUR"})),
                None,
                "{amount}"
            );
        }
    }

    #[test]
    fn accepts_only_api_version_one_or_an_omitted_header() {
        assert!(version(&HeaderMap::new()).is_ok());
        let mut supported = HeaderMap::new();
        supported.insert("x-api-version", HeaderValue::from_static("1.0"));
        assert!(version(&supported).is_ok());
        let mut unsupported = HeaderMap::new();
        unsupported.insert("x-api-version", HeaderValue::from_static("2.0"));
        assert!(version(&unsupported).is_err());
    }

    #[test]
    fn parses_timeout_milliseconds_with_defaults_and_rejects_invalid_values() {
        assert_eq!(
            env_millis("INVENTORY_ORDERS_TEST_TIMEOUT_NOT_SET_9348", 4000),
            4000
        );
        assert_eq!(parse_millis(Some("25".to_owned()), "TIMEOUT", 4000), 25);
        assert_eq!(parse_millis(None, "TIMEOUT", 4000), 4000);
        assert!(
            std::panic::catch_unwind(|| {
                parse_millis(Some("invalid".to_owned()), "TIMEOUT", 4000)
            })
            .is_err()
        );
    }

    #[tokio::test]
    #[ignore = "requires Docker"]
    async fn router_exercises_inventory_hold_and_order_http_contracts() {
        let (_container, db) = database().await;
        let (verifier, customer_token, other_customer_token, provisioner_token) =
            crate::auth::tests::router_test_credentials().await;
        let app = router(
            App {
                db: db.clone(),
                verifier,
            },
            StdDuration::from_secs(2),
        );

        assert_eq!(
            send(&app, "GET", "/health", None, None, None)
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            send(&app, "GET", "/unknown", None, None, None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(&app, "POST", "/health", None, None, None)
                .await
                .status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
        assert_eq!(
            send(
                &app,
                "PUT",
                "/internal/sessions/s1/inventory",
                None,
                None,
                Some(json!({}))
            )
            .await
            .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(
                &app,
                "PUT",
                "/internal/sessions/s1/inventory",
                Some("not-a-jwt"),
                None,
                Some(json!({}))
            )
            .await
            .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(
                &app,
                "PUT",
                "/internal/sessions/s1/inventory",
                Some(&customer_token),
                None,
                Some(json!({}))
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );

        let configuration = inventory_configuration();
        assert_eq!(
            send(
                &app,
                "PUT",
                "/internal/sessions/s1/inventory",
                Some(&provisioner_token),
                None,
                Some(json!({}))
            )
            .await
            .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            send(
                &app,
                "PUT",
                "/internal/sessions/s1/inventory",
                Some(&provisioner_token),
                None,
                Some(configuration.clone())
            )
            .await
            .status(),
            StatusCode::CREATED
        );
        assert_eq!(
            send(
                &app,
                "PUT",
                "/internal/sessions/s1/inventory",
                Some(&provisioner_token),
                None,
                Some(configuration.clone())
            )
            .await
            .status(),
            StatusCode::OK
        );
        let mut conflicting = configuration.clone();
        conflicting["eventId"] = json!("different-event");
        assert_eq!(
            send(
                &app,
                "PUT",
                "/internal/sessions/s1/inventory",
                Some(&provisioner_token),
                None,
                Some(conflicting)
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );

        assert_eq!(
            send(&app, "GET", "/sessions/missing/seats", None, None, None)
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(
                &app,
                "GET",
                "/sessions/s1/seats?limit=invalid",
                None,
                None,
                None
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            send(&app, "GET", "/sessions/s1/seats?limit=0", None, None, None)
                .await
                .status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            send(
                &app,
                "GET",
                "/sessions/s1/seats?cursor=not-valid",
                None,
                None,
                None
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            send(
                &app,
                "GET",
                "/sessions/s1/seats?cursor=_w",
                None,
                None,
                None
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
        let first_page = response_json(
            send(
                &app,
                "GET",
                "/sessions/s1/seats?limit=1&sector=Main",
                None,
                None,
                None,
            )
            .await,
        )
        .await;
        assert_eq!(first_page["items"][0]["status"], "FREE");
        let cursor = first_page["nextCursor"].as_str().unwrap();
        assert_eq!(
            response_json(
                send(
                    &app,
                    "GET",
                    &format!("/sessions/s1/seats?cursor={cursor}"),
                    None,
                    None,
                    None,
                )
                .await,
            )
            .await["items"][0]["seatId"],
            "seat-02"
        );

        let hold_key = "11111111-1111-4111-8111-111111111111";
        assert_eq!(
            send(
                &app,
                "POST",
                "/sessions/s1/holds",
                Some(&customer_token),
                Some("not-a-uuid"),
                Some(json!({"seatIds":["seat-01"]}))
            )
            .await
            .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            send(
                &app,
                "POST",
                "/sessions/s1/holds",
                Some(&customer_token),
                Some(hold_key),
                Some(json!({"seatIds":["seat-01"]}))
            )
            .await
            .status(),
            StatusCode::CREATED
        );
        let held_seats =
            response_json(send(&app, "GET", "/sessions/s1/seats", None, None, None).await).await;
        assert_eq!(held_seats["items"][0]["status"], "HELD");

        let hold = response_json(
            send(
                &app,
                "POST",
                "/sessions/s1/holds",
                Some(&customer_token),
                Some(hold_key),
                Some(json!({"seatIds":["seat-01"]})),
            )
            .await,
        )
        .await;
        let hold_id = hold["holdId"].as_str().unwrap();
        let active_hold = send(
            &app,
            "GET",
            &format!("/holds/{hold_id}"),
            Some(&customer_token),
            None,
            None,
        )
        .await;
        assert_eq!(active_hold.status(), StatusCode::OK);
        assert_eq!(active_hold.headers()["etag"], "\"1\"");
        assert_eq!(
            send(
                &app,
                "GET",
                &format!("/holds/{hold_id}"),
                Some(&other_customer_token),
                None,
                None
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );

        let order_key = "22222222-2222-4222-8222-222222222222";
        let order_response = send(
            &app,
            "POST",
            "/orders",
            Some(&customer_token),
            Some(order_key),
            Some(json!({"holdId":hold_id})),
        )
        .await;
        assert_eq!(order_response.status(), StatusCode::CREATED);
        let order = response_json(order_response).await;
        let order_id = order["orderId"].as_str().unwrap();
        assert_eq!(
            send(
                &app,
                "GET",
                &format!("/orders/{order_id}"),
                Some(&customer_token),
                None,
                None
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            send(
                &app,
                "GET",
                &format!("/orders/{order_id}"),
                Some(&other_customer_token),
                None,
                None
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            response_json(
                send(
                    &app,
                    "GET",
                    &format!("/holds/{hold_id}"),
                    Some(&customer_token),
                    None,
                    None
                )
                .await
            )
            .await["state"],
            "CONVERTED"
        );
    }
}
