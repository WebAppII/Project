//! Shared fixtures for HTTP contract and PostgreSQL integration tests (L21, L22).
//!
//! - Each database test starts its own PostgreSQL container, which is removed when dropped (Lab03b).
//!   `database()` applies all migrations; `empty_database()` lets migration tests apply them in stages.
//! - Fixtures use fixed dates for open and closed sales windows (L21).
//!   The service checks those windows against the current PostgreSQL time.

use crate::domain::{CustomerId, HoldId, OrderId, RequestKey, SeatId, SessionId};
use crate::holds::service::place_hold;
use crate::orders::service::create_order;
use crate::router::router;
use crate::state::App;
use crate::{service::ServiceError, store};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, Response},
};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::time::Duration as StdDuration;
use testcontainers::{ContainerAsync, ImageExt, core::IntoContainerPort, runners::AsyncRunner};
use testcontainers_modules::postgres::Postgres;
use tower::ServiceExt;

/// A migrated PostgreSQL 18 of its own; keep the container in a variable until the end of the test.
pub(crate) async fn database() -> (ContainerAsync<Postgres>, PgPool) {
    let (container, pool) = empty_database().await;
    sqlx::migrate!()
        .run(&pool)
        .await
        .expect("database migrations should succeed");
    (container, pool)
}

/// Starts PostgreSQL before any migrations run (L20).
pub(crate) async fn empty_database() -> (ContainerAsync<Postgres>, PgPool) {
    let container = Postgres::default()
        .with_tag("18")
        .start()
        .await
        .expect("PostgreSQL test container should start");
    let host = container.get_host().await.expect("container host");
    let port = container
        .get_host_port_ipv4(5432.tcp())
        .await
        .expect("container PostgreSQL port");
    let pool = PgPoolOptions::new()
        .max_connections(60)
        .connect(&format!(
            "postgres://postgres:postgres@{host}:{port}/postgres"
        ))
        .await
        .expect("test database should accept connections");

    (container, pool)
}

/// A pool that never connects, for requests that must be rejected before any query is sent.
pub(crate) fn unreachable_database() -> PgPool {
    PgPoolOptions::new()
        .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
        .expect("a lazy pool is created without connecting")
}

/// The identifier of the seat number `index` in the fixtures: `seat-01`, `seat-02`, ...
pub(crate) fn seat(index: usize) -> String {
    format!("seat-{index:02}")
}

/// An inventory of `seat_count` seats at 12.00 EUR whose sales are open (2000 to 2100).
pub(crate) fn open_inventory(seat_count: usize) -> Value {
    inventory(
        seat_count,
        "2000-01-01T00:00:00Z",
        "2100-01-01T00:00:00Z",
        "2100-01-02T00:00:00Z",
    )
}

/// An inventory of `seat_count` seats whose sales closed in 2001.
pub(crate) fn closed_inventory(seat_count: usize) -> Value {
    inventory(
        seat_count,
        "2000-01-01T00:00:00Z",
        "2001-01-01T00:00:00Z",
        "2001-01-02T00:00:00Z",
    )
}

fn inventory(seat_count: usize, opens: &str, closes: &str, starts: &str) -> Value {
    json!({
        "configurationVersion": 1,
        "eventId": "event-1",
        "organiserId": "organiser-1",
        "venueId": "venue-1",
        "planId": "plan-1",
        "salesOpenAt": opens,
        "salesCloseAt": closes,
        "startsAt": starts,
        "seats": (1..=seat_count).map(|index| json!({
            "seatId": seat(index),
            "sector": "Main",
            "row": "A",
            "number": index.to_string(),
            "priceTierId": "standard",
            "unitPrice": {"amount": "12.00", "currency": "EUR"}
        })).collect::<Vec<_>>()
    })
}

/// The numeric id behind the `hold_<n>` identifier of a hold response.
pub(crate) fn hold_number(hold: &Value) -> i64 {
    hold["holdId"]
        .as_str()
        .and_then(|id| id.strip_prefix("hold_"))
        .and_then(|id| id.parse().ok())
        .expect("a hold response has an id of the form hold_<n>")
}

pub(crate) async fn provisioned(db: &PgPool, session: &str, configuration: &Value) {
    assert!(
        store::insert_configuration(db, session, configuration)
            .await
            .unwrap()
    );
}

pub(crate) async fn hold(
    db: &PgPool,
    session: &str,
    customer: &str,
    key: &str,
    seats: &[String],
) -> Result<Value, ServiceError> {
    let hold = place_hold(
        db,
        &SessionId::new(session).unwrap(),
        &CustomerId::new(customer).unwrap(),
        &RequestKey::unchecked(key),
        seats
            .iter()
            .cloned()
            .map(SeatId::new)
            .collect::<Option<Vec<_>>>()
            .ok_or(ServiceError::InvalidSeatSelection)?,
    )
    .await?;
    // Assertions read the hold as clients do: its published JSON
    Ok(serde_json::to_value(hold).unwrap())
}

/// Holds one seat for `customer-1` on `session-main` (3 open seats) and returns the hold.
pub(crate) async fn held_seat(db: &PgPool) -> Value {
    provisioned(db, "session-main", &open_inventory(3)).await;
    hold(db, "session-main", "customer-1", "hold-key", &[seat(1)])
        .await
        .unwrap()
}

pub(crate) async fn order_of(db: &PgPool, hold: &Value, key: &str) -> Result<i64, ServiceError> {
    create_order(
        db,
        &CustomerId::new("customer-1").unwrap(),
        &RequestKey::unchecked(key),
        HoldId::new(hold_number(hold)).unwrap(),
        "test-order-request",
    )
    .await
    .map(OrderId::number)
}

pub(crate) const HOLD_KEY: &str = "11111111-1111-4111-8111-111111111111";
pub(crate) const ORDER_KEY: &str = "22222222-2222-4222-8222-222222222222";

/// The router over `db`, with the bearer tokens of a customer, of another customer and of Catalogue.
pub(crate) struct Client {
    pub(crate) app: Router,
    pub(crate) customer: String,
    pub(crate) other_customer: String,
    pub(crate) provisioner: String,
}

pub(crate) async fn client(db: PgPool) -> Client {
    let (verifier, customer, other_customer, provisioner) =
        crate::auth::tests::router_test_credentials().await;
    Client {
        // Timeouts are tested in error/tests.rs: here a slow container must not turn a request into a 503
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
    pub(crate) async fn send(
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

    pub(crate) async fn provision(&self, session: &str, configuration: Value) -> Response<Body> {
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

    pub(crate) async fn hold(&self, session: &str, seat_id: &str) -> Response<Body> {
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

    pub(crate) async fn get(&self, uri: &str, token: Option<&str>) -> Response<Body> {
        self.send("GET", uri, token, None, None).await
    }
}

pub(crate) async fn json_of(response: Response<Body>) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap()
}

use std::sync::{Arc, Mutex};
#[derive(Clone, Default)]
pub(crate) struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuffer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl LogBuffer {
    pub(crate) fn contents(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

/// Keep a second dispatcher alive so tracing checks the active subscriber
/// when parallel tests share HTTP callsites (L21).
pub(crate) fn isolate_tracing() -> tracing::Dispatch {
    tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default())
}
