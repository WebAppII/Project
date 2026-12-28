//! Each database test owns a PostgreSQL container until its handle is dropped (Lab03b).
//! Migration tests use `empty_database` to apply schema changes in stages (L20, L22).

use sqlx::{PgPool, postgres::PgPoolOptions};
use testcontainers::{ContainerAsync, ImageExt, core::IntoContainerPort, runners::AsyncRunner};
use testcontainers_modules::postgres::Postgres;

/// Starts PostgreSQL 18 and applies all migrations.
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

/// Creates a lazy pool for requests that should fail before database access.
pub(crate) fn unreachable_database() -> PgPool {
    PgPoolOptions::new()
        .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
        .expect("a lazy pool is created without connecting")
}
