//! Typed configuration for Inventory & Orders (L06, L10).
//!
//! Figment loads the defaults embedded from `config/default.toml`.
//! Environment variables with the same names override those defaults.
//! Only `DATABASE_URL` is required. Never commit database credentials (L24).
//!
//! # Validation rules
//!
//! | Variable                   | Rule                                      |
//! |----------------------------|-------------------------------------------|
//! | `LOG_FORMAT`               | `pretty` or `json`                        |
//! | `RUST_LOG`                 | Log levels and application overrides      |
//! | `PORT`                     | 1-65535                                   |
//! | `DATABASE_URL`             | PostgreSQL connection URL                 |
//! | `DB_MAX_CONNECTIONS`       | 1-100                                     |
//! | `DB_MAX_LIFETIME_SECS`     | 1-86400 seconds                           |
//! | `DB_ACQUIRE_TIMEOUT_MS`    | Positive and below the HTTP timeout       |
//! | `REQUEST_TIMEOUT_MS`       | 1-60000 ms                                |
//! | `KEYCLOAK_ISSUER_URI`      | HTTP(S) issuer without query or fragment  |
//! | `KEYCLOAK_JWKS_URI`        | HTTP(S) public key endpoint               |
//! | `KEYCLOAK_AUDIENCE`        | Non-empty                                 |
//! | `KEYCLOAK_JWKS_TIMEOUT_MS` | Positive and below the HTTP timeout       |
//! | `CORS_ALLOWED_ORIGINS`     | Comma-separated exact origins or empty    |
//! | `CORS_MAX_AGE_SECONDS`     | 0-86400 seconds                           |

mod error;
mod validation;

use crate::logging::LogFormat;
pub(crate) use error::ConfigError;
use figment::{
    Figment,
    providers::{Format, Serialized, Toml},
};
use serde::Deserialize;
use std::{collections::BTreeMap, fmt, time::Duration};

// -----------------------------------------------------------------------------
// Configuration types
// -----------------------------------------------------------------------------

/// Typed application configuration loaded and validated at startup
/// to fail fast on invalid settings (L06, L10).
#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub log_format: LogFormat,
    pub log_filter: tracing_subscriber::EnvFilter,
    pub port: u16,
    pub database: DatabaseConfig,
    pub request_timeout: Duration,
    pub keycloak: KeycloakConfig,
    pub cors: CorsConfig,
}

/// PostgreSQL connection settings and pool limits (L17).
#[derive(Clone)]
pub(crate) struct DatabaseConfig {
    pub url: String,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
    pub max_lifetime: Duration,
}

/// Keycloak issuer, public key endpoint, and expected audience
/// used to validate access tokens (L23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeycloakConfig {
    pub issuer: String,
    pub jwks_url: String,
    pub audience: String,
    pub jwks_timeout: Duration,
}

/// Allowed browser origins and preflight cache duration (L13, L24).
/// An empty list disables the CORS layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CorsConfig {
    pub allowed_origins: Vec<String>,
    pub max_age: Duration,
}

// Keep credentials out of diagnostic output, including Config's derived Debug (L25).
impl fmt::Debug for DatabaseConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseConfig")
            .field("url", &"[REDACTED]")
            .field("max_connections", &self.max_connections)
            .field("acquire_timeout", &self.acquire_timeout)
            .field("max_lifetime", &self.max_lifetime)
            .finish()
    }
}

// -----------------------------------------------------------------------------
// Configuration sources
// -----------------------------------------------------------------------------

const DEFAULTS: &str = include_str!("../../config/default.toml");

// Keep numeric environment values as text until validation so one malformed
// number does not prevent reporting errors in other settings (L10).
#[derive(Deserialize)]
#[serde(untagged)]
enum Number {
    Integer(u64),
    Text(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
struct Settings {
    log_format: String,
    rust_log: String,
    port: Number,
    database_url: Option<String>,
    db_max_connections: Number,
    db_max_lifetime_secs: Number,
    db_acquire_timeout_ms: Number,
    request_timeout_ms: Number,
    keycloak_issuer_uri: String,
    keycloak_jwks_uri: String,
    keycloak_audience: String,
    keycloak_jwks_timeout_ms: Number,
    cors_allowed_origins: String,
    cors_max_age_seconds: Number,
}

impl Config {
    /// Validate before connecting to PostgreSQL or binding the HTTP listener (L10).
    pub(crate) fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Tests supply values without mutating the process environment (L21).
    pub(crate) fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        // Only read known keys. Preserve literal strings, including URLs and commas.
        let keys = [
            "LOG_FORMAT",
            "RUST_LOG",
            "PORT",
            "DATABASE_URL",
            "DB_MAX_CONNECTIONS",
            "DB_MAX_LIFETIME_SECS",
            "DB_ACQUIRE_TIMEOUT_MS",
            "REQUEST_TIMEOUT_MS",
            "KEYCLOAK_ISSUER_URI",
            "KEYCLOAK_JWKS_URI",
            "KEYCLOAK_AUDIENCE",
            "KEYCLOAK_JWKS_TIMEOUT_MS",
            "CORS_ALLOWED_ORIGINS",
            "CORS_MAX_AGE_SECONDS",
        ];
        let overrides: BTreeMap<_, _> = keys
            .into_iter()
            .filter_map(|key| lookup(key).map(|value| (key.to_owned(), value.trim().to_owned())))
            .collect();

        let settings: Settings = Figment::new()
            .merge(Toml::string(DEFAULTS))
            .merge(Serialized::defaults(overrides))
            .extract()
            .map_err(|_| {
                ConfigError(vec![
                    "config/default.toml must match the configuration schema".into(),
                ])
            })?;
        settings.validate()
    }
}

// -----------------------------------------------------------------------------
// Test fixtures
// -----------------------------------------------------------------------------

#[cfg(test)]
fn test_defaults() -> Config {
    Config::from_lookup(|key| (key == "DATABASE_URL").then(|| "postgres://localhost/test".into()))
        .expect("valid embedded defaults")
}

#[cfg(test)]
impl Default for KeycloakConfig {
    fn default() -> Self {
        test_defaults().keycloak
    }
}

#[cfg(test)]
impl Default for CorsConfig {
    fn default() -> Self {
        test_defaults().cors
    }
}

#[cfg(test)]
mod tests;
