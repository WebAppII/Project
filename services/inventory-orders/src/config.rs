//! Typed, validated configuration of Inventory & Orders (L06, L10: configurable, fail fast).
//!
//! Every environment-dependent value is read here, once, at start-up. An invalid value stops the
//! service before it binds its port, and the error lists every invalid variable at once.
//!
//! | Variable                | Default                                                        | Rule                                |
//! |-------------------------|----------------------------------------------------------------|-------------------------------------|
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
    // Only `main` calls it, and `main` is not part of the test build: tests use `from_lookup`
    #[cfg_attr(test, allow(dead_code))]
    pub(crate) fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads and validates the configuration through [lookup], so tests need no process environment.
    pub(crate) fn from_lookup(
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let mut reader = Reader {
            lookup: &lookup,
            errors: Vec::new(),
        };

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

        if !reader.errors.is_empty() {
            return Err(ConfigError(reader.errors));
        }
        Ok(Self {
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
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config(variables: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let variables: HashMap<String, String> = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Config::from_lookup(|name| variables.get(name).cloned())
    }

    const DATABASE: (&str, &str) = ("DATABASE_URL", "postgres://user:secret@db:5432/inventory");

    #[test]
    fn startup_configuration_reads_the_process_environment() {
        const CHILD: &str = "INVENTORY_CONFIG_TEST_CHILD";

        if std::env::var_os(CHILD).is_some() {
            let config = Config::from_env().expect("the child configuration should be valid");
            assert_eq!(config.database.url, DATABASE.1);
            assert_eq!(config.port, 18082);
            return;
        }

        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .arg("--exact")
            .arg("config::tests::startup_configuration_reads_the_process_environment")
            .env_clear()
            .env(CHILD, "1")
            .env(DATABASE.0, DATABASE.1)
            .env("PORT", "18082");

        if let Some(profile_file) = std::env::var_os("LLVM_PROFILE_FILE") {
            command.env("LLVM_PROFILE_FILE", profile_file);
        }

        let result = command
            .output()
            .expect("the configuration test should start");
        let stdout = String::from_utf8_lossy(&result.stdout);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            result.status.success(),
            "Child test failed:\n{stdout}\n{stderr}"
        );
    }

    #[test]
    fn startup_configuration_debug_lists_each_error_on_its_own_line() {
        let error = ConfigError(vec![
            "DATABASE_URL is required".into(),
            "PORT is invalid".into(),
        ]);

        assert_eq!(
            format!("{error:?}"),
            "invalid configuration\n  - DATABASE_URL is required\n  - PORT is invalid\n"
        );
    }

    #[test]
    fn only_the_database_url_is_required_and_the_rest_has_defaults() {
        let config = config(&[DATABASE]).unwrap();

        assert_eq!(config.port, 8082);
        assert_eq!(config.database.max_connections, 12);
        assert_eq!(config.database.acquire_timeout, Duration::from_millis(3000));
        assert_eq!(config.request_timeout, Duration::from_millis(4000));
        assert_eq!(config.keycloak, KeycloakConfig::default());
        assert_eq!(config.cors, CorsConfig::default());
    }

    #[test]
    fn every_variable_is_read() {
        let config = config(&[
            ("DATABASE_URL", "postgresql://db/inventory"),
            ("PORT", "9000"),
            ("DB_MAX_CONNECTIONS", "20"),
            ("DB_ACQUIRE_TIMEOUT_MS", "500"),
            ("REQUEST_TIMEOUT_MS", "2000"),
            ("KEYCLOAK_ISSUER_URI", "https://id.example.com/realms/t"),
            ("KEYCLOAK_JWKS_URI", "http://keycloak:8080/certs"),
            ("KEYCLOAK_AUDIENCE", "inventory"),
            ("CORS_ALLOWED_ORIGINS", " , https://app.example.com ,, "),
            ("CORS_MAX_AGE_SECONDS", "17"),
        ])
        .unwrap();

        assert_eq!(config.port, 9000);
        assert_eq!(config.database.url, "postgresql://db/inventory");
        assert_eq!(config.database.max_connections, 20);
        assert_eq!(config.database.acquire_timeout, Duration::from_millis(500));
        assert_eq!(config.request_timeout, Duration::from_millis(2000));
        assert_eq!(config.keycloak.issuer, "https://id.example.com/realms/t");
        assert_eq!(config.keycloak.jwks_url, "http://keycloak:8080/certs");
        assert_eq!(config.keycloak.audience, "inventory");
        assert_eq!(config.cors.allowed_origins, vec!["https://app.example.com"]);
        assert_eq!(config.cors.max_age, Duration::from_secs(17));
    }

    #[test]
    fn an_empty_origin_list_disables_cors() {
        let config = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", " , , ")]).unwrap();

        assert!(config.cors.allowed_origins.is_empty());
    }

    #[test]
    fn a_missing_database_url_stops_the_service() {
        let error = config(&[]).unwrap_err();

        assert_eq!(
            error,
            ConfigError(vec!["DATABASE_URL is required".to_owned()])
        );
    }

    #[test]
    fn every_invalid_variable_is_reported_at_once() {
        let error = config(&[
            ("DATABASE_URL", "mysql://db"),
            ("PORT", "0"),
            ("DB_MAX_CONNECTIONS", "many"),
            ("REQUEST_TIMEOUT_MS", "100000"),
            ("KEYCLOAK_ISSUER_URI", "keycloak:8080"),
            ("KEYCLOAK_AUDIENCE", " "),
            ("CORS_ALLOWED_ORIGINS", "*,https://app.example.com/path"),
            ("CORS_MAX_AGE_SECONDS", "-1"),
        ])
        .unwrap_err();

        let names: Vec<&str> = error
            .0
            .iter()
            .map(|line| line.split(' ').next().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "PORT",
                "DATABASE_URL",
                "DB_MAX_CONNECTIONS",
                "REQUEST_TIMEOUT_MS",
                "KEYCLOAK_ISSUER_URI",
                "KEYCLOAK_AUDIENCE",
                "CORS_ALLOWED_ORIGINS",
                "CORS_ALLOWED_ORIGINS",
                "CORS_MAX_AGE_SECONDS",
            ]
        );
        assert!(
            error
                .to_string()
                .starts_with("invalid configuration: PORT must be")
        );
    }

    #[test]
    fn the_pool_must_give_up_before_the_request_does() {
        let error = config(&[
            DATABASE,
            ("DB_ACQUIRE_TIMEOUT_MS", "4000"),
            ("REQUEST_TIMEOUT_MS", "4000"),
        ])
        .unwrap_err();

        assert!(
            error.0[0].starts_with("DB_ACQUIRE_TIMEOUT_MS must be lower than REQUEST_TIMEOUT_MS")
        );
    }

    #[test]
    fn origin_patterns_need_a_scheme_and_a_host_without_path() {
        for valid in [
            "https://app.example.com",
            "http://localhost:*",
            "http://localhost:3000",
        ] {
            assert!(valid_origin_pattern(valid), "{valid}");
        }
        for invalid in [
            "*",
            "app.example.com",
            "https://",
            "https://a.com/",
            "https://*.a.com",
        ] {
            assert!(!valid_origin_pattern(invalid), "{invalid}");
        }
    }
}
