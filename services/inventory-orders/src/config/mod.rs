//! Typed, validated configuration of Inventory & Orders (L06, L10: configurable, fail fast).
//!
//! Every environment-dependent value is read here, once, at start-up. An invalid value stops the
//! service before it binds its port, and the error lists every invalid variable at once.
//!
//! | Variable                | Default                                                        | Rule                                |
//! |-------------------------|----------------------------------------------------------------|-------------------------------------|
//! | `LOG_FORMAT` | `pretty` | pretty or json |
//! | `RUST_LOG` | `info` | level and optional inventory_orders module overrides |
//! | `PORT`                  | `8082`                                                         | 1-65535                             |
//! | `DATABASE_URL`          | required                                                       | `postgres://` or `postgresql://`    |
//! | `DB_MAX_CONNECTIONS`    | `12`                                                           | 1-100                               |
//! | `DB_ACQUIRE_TIMEOUT_MS` | `3000`                                                         | 1 ms or more, below the request one |
//! | `REQUEST_TIMEOUT_MS`    | `4000`                                                         | 1-60000                             |
//! | `KEYCLOAK_ISSUER_URI`   | `http://localhost:8080/realms/ticketing`                       | `http://` or `https://` URL         |
//! | `KEYCLOAK_JWKS_URI`     | `<issuer default>/protocol/openid-connect/certs`               | `http://` or `https://` URL         |
//! | `KEYCLOAK_AUDIENCE`     | `inventory-orders`                                             | not empty                           |
//! | `CORS_ALLOWED_ORIGINS`  | `http://localhost:*,http://127.0.0.1:*`                        | origins or `scheme://host:*`; empty disables CORS |
//! | `CORS_MAX_AGE_SECONDS`  | `3600`                                                         | 0-86400                             |

use std::{fmt, time::Duration};

const DEFAULT_PORT: u16 = 8082;
const DEFAULT_DB_MAX_CONNECTIONS: u32 = 12;
// Timeout budget (L13): the caller (Catalogue) waits 5 s, so this service gives up earlier,
// and waiting for a pooled connection takes only part of the request budget.
const DEFAULT_DB_ACQUIRE_TIMEOUT_MS: u64 = 3000;
const DEFAULT_REQUEST_TIMEOUT_MS: u64 = 4000;
const DEFAULT_ISSUER: &str = "http://localhost:8080/realms/ticketing";
const DEFAULT_JWKS: &str = "http://localhost:8080/realms/ticketing/protocol/openid-connect/certs";
const DEFAULT_AUDIENCE: &str = "inventory-orders";
const DEFAULT_CORS_ORIGINS: &str = "http://localhost:*,http://127.0.0.1:*";
const DEFAULT_CORS_MAX_AGE_SECONDS: u64 = 3600;

#[derive(Debug, Clone)]
pub(crate) struct Config {
    pub log_format: crate::logging::LogFormat,
    pub log_filter: tracing_subscriber::EnvFilter,
    pub port: u16,
    pub database: DatabaseConfig,
    pub request_timeout: Duration,
    pub keycloak: KeycloakConfig,
    pub cors: CorsConfig,
}

#[derive(Debug, Clone)]
pub(crate) struct DatabaseConfig {
    pub url: String,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeycloakConfig {
    pub issuer: String,
    pub jwks_url: String,
    pub audience: String,
}

/// Browser origins allowed to call the API; an empty list disables CORS (behind the API gateway).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CorsConfig {
    pub allowed_origins: Vec<String>,
    pub max_age: Duration,
}

impl Default for KeycloakConfig {
    fn default() -> Self {
        Self {
            issuer: DEFAULT_ISSUER.to_owned(),
            jwks_url: DEFAULT_JWKS.to_owned(),
            audience: DEFAULT_AUDIENCE.to_owned(),
        }
    }
}

impl Default for CorsConfig {
    fn default() -> Self {
        Self {
            allowed_origins: origin_list(DEFAULT_CORS_ORIGINS),
            max_age: Duration::from_secs(DEFAULT_CORS_MAX_AGE_SECONDS),
        }
    }
}

/// Every invalid variable, one line each, so a deployment is fixed in one round.
#[derive(PartialEq, Eq)]
pub(crate) struct ConfigError(Vec<String>);

/// `main` prints a returned error with `Debug`: show the readable message, one variable per line.
impl fmt::Debug for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "invalid configuration")?;
        self.0.iter().try_for_each(|line| writeln!(f, "  - {line}"))
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid configuration: {}", self.0.join("; "))
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Reads and validates the configuration from the process environment.
    // The process-environment test calls this in a child process.
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads and validates the configuration through `lookup`, so tests need no process environment.
    pub(crate) fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let mut reader = Reader {
            lookup: &lookup,
            errors: Vec::new(),
        };

        use crate::logging::{LogFormat, levels};
        let log_format = match reader.text("LOG_FORMAT", "pretty").as_str() {
            "pretty" => LogFormat::Pretty,
            "json" => LogFormat::Json,
            _ => {
                reader.error("LOG_FORMAT", "expected pretty or json");
                LogFormat::Pretty
            }
        };
        let log_filter = levels(&reader.text("RUST_LOG", "info"));
        if log_filter.is_none() {
            reader.error("RUST_LOG", "expected levels for inventory_orders modules");
        }
        let port = reader.number("PORT", DEFAULT_PORT, 1, u16::MAX);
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
        let acquire_ms = reader.number(
            "DB_ACQUIRE_TIMEOUT_MS",
            DEFAULT_DB_ACQUIRE_TIMEOUT_MS,
            1,
            u64::MAX,
        );
        let request_ms = reader.number("REQUEST_TIMEOUT_MS", DEFAULT_REQUEST_TIMEOUT_MS, 1, 60_000);
        if acquire_ms >= request_ms {
            reader.error(
                "DB_ACQUIRE_TIMEOUT_MS",
                "must be lower than REQUEST_TIMEOUT_MS, so a request can still answer after waiting",
            );
        }

        let issuer = reader.url("KEYCLOAK_ISSUER_URI", DEFAULT_ISSUER);
        let jwks_url = reader.url("KEYCLOAK_JWKS_URI", DEFAULT_JWKS);
        let audience = reader.text("KEYCLOAK_AUDIENCE", DEFAULT_AUDIENCE);
        if audience.is_empty() {
            reader.error("KEYCLOAK_AUDIENCE", "must not be empty");
        }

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
        let max_age = reader.number(
            "CORS_MAX_AGE_SECONDS",
            DEFAULT_CORS_MAX_AGE_SECONDS,
            0,
            86_400,
        );

        let Some(log_filter) = log_filter else {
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
                url: url.unwrap_or_default(),
                max_connections,
                acquire_timeout: Duration::from_millis(acquire_ms),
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

/// Reads variables and collects every problem instead of stopping at the first one.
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

/// Splits a comma-separated list, ignoring blanks; an empty list disables CORS.
fn origin_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(str::to_owned)
        .collect()
}

/// An origin is `scheme://host[:port]`, or `scheme://host:*` for any port: no path, no wildcard host.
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

#[cfg(test)]
mod tests;
