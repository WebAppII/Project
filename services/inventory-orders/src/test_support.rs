//! Fixtures shared by `contract_tests.rs` and `db_tests.rs`.
//!
//! - Each database test starts its own PostgreSQL container, which is removed when dropped (Lab03b).
//!   `database()` applies all migrations; `empty_database()` lets migration tests apply them in stages.
//! - Fixtures use fixed dates for open and closed sales windows (L21).
//!   The service checks those windows against the current PostgreSQL time.

use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use testcontainers::{ContainerAsync, ImageExt, core::IntoContainerPort, runners::AsyncRunner};
use testcontainers_modules::postgres::Postgres;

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

/// The identifier of the seat number [index] in the fixtures: `seat-01`, `seat-02`, ...
pub(crate) fn seat(index: usize) -> String {
    format!("seat-{index:02}")
}

/// An inventory of [seat_count] seats at 12.00 EUR whose sales are open (2000 to 2100).
pub(crate) fn open_inventory(seat_count: usize) -> Value {
    inventory(
        seat_count,
        "2000-01-01T00:00:00Z",
        "2100-01-01T00:00:00Z",
        "2100-01-02T00:00:00Z",
    )
}

/// An inventory of [seat_count] seats whose sales closed in 2001.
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
