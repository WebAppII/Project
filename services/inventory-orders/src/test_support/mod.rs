//! Shared fixtures for HTTP contract and PostgreSQL integration tests (L21, L22).

mod client;
mod database;
mod fixtures;
mod logging;

pub(crate) use client::{Client, HOLD_KEY, ORDER_KEY, client, client_with_leases, json_of};
pub(crate) use database::{database, empty_database, unreachable_database};
pub(crate) use fixtures::{
    closed_inventory, held_seat, hold, hold_number, open_inventory, order_of, provisioned, seat,
};
pub(crate) use logging::{LogBuffer, isolate_tracing};
