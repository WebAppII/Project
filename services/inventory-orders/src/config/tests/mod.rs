//! Tests for startup configuration, validation and error reporting (L06, L10).
//!
//! Most tests use a HashMap to simulate environment variables.
//! One test uses a child process to verify real environment variable
//! loading without interfering with other tests (L21).

use super::*;
use std::collections::HashMap;

mod cors;
mod database;
mod defaults;
mod environment;
mod errors;
mod http;
mod keycloak;
mod logging;

const DATABASE: (&str, &str) = ("DATABASE_URL", "postgres://user:secret@db:5432/inventory");

fn config(variables: &[(&str, &str)]) -> Result<Config, ConfigError> {
    let variables: HashMap<String, String> = variables
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Config::from_lookup(|name| variables.get(name).cloned())
}
