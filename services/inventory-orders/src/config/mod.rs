//! Typed configuration for Inventory & Orders (L06, L10).
//!
//! Configuration is loaded and validated at startup. All detected errors
//! are reported together before the server starts accepting requests.
//!
//! # Environment variables
//!
//! Default values apply when the corresponding variable is absent.
//!
//! | Variable                | Default             | Validation rule                      |
//! |-------------------------|---------------------|--------------------------------------|
//! | `LOG_FORMAT`            | `pretty`            | `pretty` or `json`                   |
//! | `RUST_LOG`              | `info`              | Valid logging directives             |
//! | `PORT`                  | `8082`              | 1-65535                              |
//! | `DATABASE_URL`          | Required            | PostgreSQL URI prefix                |
//! | `DB_MAX_CONNECTIONS`    | `12`                | 1-100                                |
//! | `DB_MAX_LIFETIME_SECS`  | `1800`              | 1-86400 seconds                      |
//! | `DB_ACQUIRE_TIMEOUT_MS` | `3000`              | 1 ms to below `REQUEST_TIMEOUT_MS`   |
//! | `REQUEST_TIMEOUT_MS`    | `4000`              | 1-60000 ms                           |
//! | `KEYCLOAK_ISSUER_URI`   | `DEFAULT_ISSUER`    | HTTP or HTTPS prefix                 |
//! | `KEYCLOAK_JWKS_URI`     | `DEFAULT_JWKS`      | HTTP or HTTPS prefix                 |
//! | `KEYCLOAK_AUDIENCE`     | `inventory-orders`  | Non-empty                            |
//! | `CORS_ALLOWED_ORIGINS`  | See below           | Empty list disables CORS             |
//! | `CORS_MAX_AGE_SECONDS`  | `3600`              | 0-86400 seconds                      |
//!
//! # Local development defaults
//!
//! - Keycloak issuer: `http://localhost:8080/realms/ticketing`
//! - JWKS endpoint: `http://localhost:8080/realms/ticketing/protocol/openid-connect/certs`
//! - CORS origins: `http://localhost:*,http://127.0.0.1:*`                               |

use crate::logging::{LogFormat, levels};
use std::{fmt, time::Duration};

// -----------------------------------------------------------------------------
// Default configuration values
// -----------------------------------------------------------------------------

const DEFAULT_PORT: u16 = 8082;
const DEFAULT_DB_MAX_CONNECTIONS: u32 = 12;

// Retire pooled connections after 30 minutes by default (L17).
const DEFAULT_DB_MAX_LIFETIME_SECS: u64 = 1800;

// The default pool wait leaves time to respond within the HTTP timeout (L13).
const DEFAULT_DB_ACQUIRE_TIMEOUT_MS: u64 = 3000;
const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 4000;

const DEFAULT_ISSUER: &str = "http://localhost:8080/realms/ticketing";
const DEFAULT_JWKS: &str = "http://localhost:8080/realms/ticketing/protocol/openid-connect/certs";
const DEFAULT_AUDIENCE: &str = "inventory-orders";

const DEFAULT_CORS_ORIGINS: &str = "http://localhost:*,http://127.0.0.1:*";
const DEFAULT_CORS_MAX_AGE_SECONDS: u64 = 3600;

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
#[derive(Debug, Clone)]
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
}

/// Allowed browser origins and preflight cache duration (L13, L24).
/// An empty origin list disables cross-origin access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CorsConfig {
    pub allowed_origins: Vec<String>,
    pub max_age: Duration,
}

// -----------------------------------------------------------------------------
// Default implementations
// -----------------------------------------------------------------------------

/// Provides the default Keycloak configuration for local development.
impl Default for KeycloakConfig {
    fn default() -> Self {
        Self {
            issuer: DEFAULT_ISSUER.to_owned(),
            jwks_url: DEFAULT_JWKS.to_owned(),
            audience: DEFAULT_AUDIENCE.to_owned(),
        }
    }
}

/// Provides the default allowed origins and preflight cache duration.
impl Default for CorsConfig {
    fn default() -> Self {
        Self {
            allowed_origins: origin_list(DEFAULT_CORS_ORIGINS),
            max_age: Duration::from_secs(DEFAULT_CORS_MAX_AGE_SECONDS),
        }
    }
}

// -----------------------------------------------------------------------------
// Configuration errors and formatting
// -----------------------------------------------------------------------------

/// Collects configuration errors and identifies invalid environment
/// variables before application startup completes (L06, L10).
#[derive(PartialEq, Eq)]
pub(crate) struct ConfigError(Vec<String>);

/// Formats configuration errors for `main`, listing each validation
/// error on a separate line.
impl fmt::Debug for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "invalid configuration")?;

        for line in &self.0 {
            writeln!(f, "  - {line}")?;
        }

        Ok(())
    }
}

/// Formats configuration errors as a single line separated by semicolons.
impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid configuration: {}", self.0.join("; "))
    }
}

impl std::error::Error for ConfigError {}

// -----------------------------------------------------------------------------
// Configuration reading and validation helpers
// -----------------------------------------------------------------------------

/// Borrows a lookup function and collects validation errors so that
/// all detected problems can be reported together.
struct Reader<'a, F: Fn(&str) -> Option<String>> {
    lookup: &'a F,
    errors: Vec<String>,
}

impl<F: Fn(&str) -> Option<String>> Reader<'_, F> {
    fn error(&mut self, name: &str, reason: &str) {
        self.errors.push(format!("{name} {reason}"));
    }

    fn text(&self, name: &str, default: &str) -> String {
        (self.lookup)(name)
            .map(|value| value.trim().to_owned())
            .unwrap_or_else(|| default.to_owned())
    }

    fn required(&mut self, name: &str) -> Option<String> {
        let value = (self.lookup)(name)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        if value.is_none() {
            self.error(name, "is required");
        }
        value
    }

    fn number<T>(&mut self, name: &str, default: T, min: T, max: T) -> T
    where
        T: std::str::FromStr + PartialOrd + fmt::Display + Copy,
    {
        let Some(raw) = (self.lookup)(name) else {
            return default;
        };
        match raw.trim().parse::<T>() {
            Ok(value) if value >= min && value <= max => value,
            _ => {
                self.error(
                    name,
                    &format!("must be a whole number from {min} to {max}, got '{raw}'"),
                );
                default
            }
        }
    }

    fn url(&mut self, name: &str, default: &str) -> String {
        let value = self.text(name, default);
        if !(value.starts_with("http://") || value.starts_with("https://")) {
            self.error(name, "must be an http:// or https:// URL");
        }
        value
    }
}

// -----------------------------------------------------------------------------
// Configuration loading and validation
// -----------------------------------------------------------------------------

impl Config {
    /// Loads and validates configuration from the process environment
    /// at startup (L06, L10).
    pub(crate) fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Accepts a configuration lookup function so tests can supply
    /// values without modifying the process environment (L21).
    pub(crate) fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let mut reader = Reader {
            lookup: &lookup,
            errors: Vec::new(),
        };

        // Logging configuration.
        let log_format = match reader.text("LOG_FORMAT", "pretty").as_str() {
            "pretty" => Some(LogFormat::Pretty),
            "json" => Some(LogFormat::Json),
            _ => {
                reader.error("LOG_FORMAT", "expected pretty or json");
                None
            }
        };

        let log_filter = levels(&reader.text("RUST_LOG", "info"));
        if log_filter.is_none() {
            reader.error("RUST_LOG", "expected levels for inventory_orders modules");
        }

        let port = reader.number("PORT", DEFAULT_PORT, 1, u16::MAX);

        // Database connection and pool configuration.
        let url = reader.required("DATABASE_URL");
        if let Some(url) = &url
            && !(url.starts_with("postgres://") || url.starts_with("postgresql://"))
        {
            reader.error(
                "DATABASE_URL",
                "must start with postgres:// or postgresql://",
            );
        }

        let max_connections =
            reader.number("DB_MAX_CONNECTIONS", DEFAULT_DB_MAX_CONNECTIONS, 1, 100);

        let lifetime_secs = reader.number(
            "DB_MAX_LIFETIME_SECS",
            DEFAULT_DB_MAX_LIFETIME_SECS,
            1,
            86_400,
        );

        let acquire_ms = reader.number(
            "DB_ACQUIRE_TIMEOUT_MS",
            DEFAULT_DB_ACQUIRE_TIMEOUT_MS,
            1,
            u64::MAX,
        );

        let request_ms = reader.number("REQUEST_TIMEOUT_MS", DEFAULT_REQUEST_TIMEOUT_MS, 1, 60_000);

        // Leave part of the request timeout budget available after
        // waiting for a database connection (L13).
        if acquire_ms >= request_ms {
            reader.error(
                "DB_ACQUIRE_TIMEOUT_MS",
                "must be lower than REQUEST_TIMEOUT_MS, so a request can still answer after waiting",
            );
        }

        // Keycloak configuration for JWT validation (L23).
        let issuer = reader.url("KEYCLOAK_ISSUER_URI", DEFAULT_ISSUER);
        let jwks_url = reader.url("KEYCLOAK_JWKS_URI", DEFAULT_JWKS);
        let audience = reader.text("KEYCLOAK_AUDIENCE", DEFAULT_AUDIENCE);

        if audience.is_empty() {
            reader.error("KEYCLOAK_AUDIENCE", "must not be empty");
        }

        // Read and validate the configured CORS origins (L24).
        let allowed_origins =
            origin_list(&reader.text("CORS_ALLOWED_ORIGINS", DEFAULT_CORS_ORIGINS));

        for origin in &allowed_origins {
            if !valid_origin_pattern(origin) {
                reader.error(
                    "CORS_ALLOWED_ORIGINS",
                    &format!("'{origin}' is not an origin such as https://app.example.com or http://localhost:*"),
                );
            }
        }

        // Configure how long browsers may cache CORS preflight responses (L13).
        let max_age = reader.number(
            "CORS_MAX_AGE_SECONDS",
            DEFAULT_CORS_MAX_AGE_SECONDS,
            0,
            86_400,
        );

        // Reject invalid configuration before starting the application (L06, L10).
        let (Some(log_format), Some(log_filter), Some(url)) = (log_format, log_filter, url) else {
            return Err(ConfigError(reader.errors));
        };

        if !reader.errors.is_empty() {
            return Err(ConfigError(reader.errors));
        }

        Ok(Self {
            log_format,
            log_filter,
            port,
            database: DatabaseConfig {
                url,
                max_connections,
                acquire_timeout: Duration::from_millis(acquire_ms),
                max_lifetime: Duration::from_secs(lifetime_secs),
            },
            request_timeout: Duration::from_millis(request_ms),
            keycloak: KeycloakConfig {
                issuer,
                jwks_url,
                audience,
            },
            cors: CorsConfig {
                allowed_origins,
                max_age: Duration::from_secs(max_age),
            },
        })
    }
}

// -----------------------------------------------------------------------------
// CORS parsing and validation
// -----------------------------------------------------------------------------

/// Splits comma-separated origins and skips empty entries.
fn origin_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Checks the HTTP(S) prefix and rejects paths, spaces and wildcard hosts.
/// A trailing `:*` allows any port.
fn valid_origin_pattern(origin: &str) -> bool {
    let Some(rest) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    let host = rest.strip_suffix(":*").unwrap_or(rest);
    !host.is_empty() && !host.contains(['/', '*', ' '])
}

// -----------------------------------------------------------------------------
// Tests
// -----------------------------------------------------------------------------

#[cfg(test)]
mod tests;
