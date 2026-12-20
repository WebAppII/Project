//! Validate individual settings and cross-field constraints before startup (L10).

use super::{
    Config, ConfigError, CorsConfig, DatabaseConfig, KeycloakConfig, LogFormat, Number, Settings,
};
use crate::logging::levels;
use reqwest::Url;
use std::time::Duration;

impl Number {
    fn checked(&self, name: &str, min: u64, max: u64, errors: &mut Vec<String>) -> Option<u64> {
        let n = match self {
            Self::Integer(n) => Some(*n),
            Self::Text(raw) => raw.parse().ok(),
        };
        let n = n.filter(|n| (min..=max).contains(n));
        if n.is_none() {
            errors.push(format!("{name} must be a whole number from {min} to {max}"));
        }
        n
    }
}

// Reject empty authorities and embedded credentials before using Keycloak URLs.
fn endpoint(raw: &str, issuer: bool) -> bool {
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    matches!(scheme, "http" | "https")
        && !authority.is_empty()
        && !authority.contains(['@', '*'])
        && !authority.ends_with(':')
        && !raw.contains(['\\', '#'])
        && !raw.chars().any(|c| c.is_whitespace() || c.is_control())
        && Url::parse(raw).is_ok_and(|url| url.has_host() && (!issuer || url.query().is_none()))
}

/// Only accept exact browser origins without paths or wildcard ports (L24).
pub(super) fn valid_origin_pattern(raw: &str) -> bool {
    endpoint(raw, true)
        && raw
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.contains('/'))
        && Url::parse(raw).is_ok_and(|url| url.origin().ascii_serialization() == raw)
}

impl Settings {
    pub(super) fn validate(self) -> Result<Config, ConfigError> {
        let mut errors = Vec::new();
        let log_format = match self.log_format.as_str() {
            "pretty" => Some(LogFormat::Pretty),
            "json" => Some(LogFormat::Json),
            _ => {
                errors.push("LOG_FORMAT expected pretty or json".into());
                None
            }
        };
        let filter = levels(&self.rust_log);
        if filter.is_none() {
            errors.push("RUST_LOG expected levels for inventory_orders modules".into());
        }

        let port = self.port.checked("PORT", 1, u16::MAX.into(), &mut errors);
        let url = self.database_url.unwrap_or_default();
        if url.is_empty() {
            errors.push("DATABASE_URL is required".into());
        } else if !(url.starts_with("postgres://") || url.starts_with("postgresql://"))
            || url.parse::<sqlx::postgres::PgConnectOptions>().is_err()
        {
            errors.push("DATABASE_URL must be a PostgreSQL connection URL".into());
        }

        let connections =
            self.db_max_connections
                .checked("DB_MAX_CONNECTIONS", 1, 100, &mut errors);
        let lifetime =
            self.db_max_lifetime_secs
                .checked("DB_MAX_LIFETIME_SECS", 1, 86400, &mut errors);
        let acquire =
            self.db_acquire_timeout_ms
                .checked("DB_ACQUIRE_TIMEOUT_MS", 1, u64::MAX, &mut errors);
        let request = self
            .request_timeout_ms
            .checked("REQUEST_TIMEOUT_MS", 1, 60000, &mut errors);
        let jwks = self.keycloak_jwks_timeout_ms.checked(
            "KEYCLOAK_JWKS_TIMEOUT_MS",
            1,
            u64::MAX,
            &mut errors,
        );

        // Each dependency must time out before the enclosing HTTP request (L13).
        for (name, value) in [
            ("DB_ACQUIRE_TIMEOUT_MS", acquire),
            ("KEYCLOAK_JWKS_TIMEOUT_MS", jwks),
        ] {
            if let (Some(inner), Some(outer)) = (value, request)
                && inner >= outer
            {
                errors.push(format!("{name} must be lower than REQUEST_TIMEOUT_MS"));
            }
        }

        if !endpoint(&self.keycloak_issuer_uri, true) {
            errors.push("KEYCLOAK_ISSUER_URI must be a valid HTTP(S) issuer URL".into());
        }
        if !endpoint(&self.keycloak_jwks_uri, false) {
            errors.push("KEYCLOAK_JWKS_URI must be a valid HTTP(S) URL".into());
        }
        if self.keycloak_audience.is_empty() {
            errors.push("KEYCLOAK_AUDIENCE must not be empty".into());
        }

        let allowed_origins: Vec<_> = self
            .cors_allowed_origins
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        for origin in &allowed_origins {
            if !valid_origin_pattern(origin) {
                errors.push(
                    "CORS_ALLOWED_ORIGINS expected an exact origin such as https://app.example.com"
                        .into(),
                );
            }
        }
        let max_age =
            self.cors_max_age_seconds
                .checked("CORS_MAX_AGE_SECONDS", 0, 86400, &mut errors);

        let (
            Some(log_format),
            Some(log_filter),
            Some(port),
            Some(connections),
            Some(lifetime),
            Some(acquire),
            Some(request),
            Some(jwks),
            Some(max_age),
        ) = (
            log_format,
            filter,
            port,
            connections,
            lifetime,
            acquire,
            request,
            jwks,
            max_age,
        )
        else {
            return Err(ConfigError(errors));
        };
        if !errors.is_empty() {
            return Err(ConfigError(errors));
        }

        Ok(Config {
            log_format,
            log_filter,
            port: port as u16,
            database: DatabaseConfig {
                url,
                max_connections: connections as u32,
                acquire_timeout: Duration::from_millis(acquire),
                max_lifetime: Duration::from_secs(lifetime),
            },
            request_timeout: Duration::from_millis(request),
            keycloak: KeycloakConfig {
                issuer: self.keycloak_issuer_uri,
                jwks_url: self.keycloak_jwks_uri,
                audience: self.keycloak_audience,
                jwks_timeout: Duration::from_millis(jwks),
            },
            cors: CorsConfig {
                allowed_origins,
                max_age: Duration::from_secs(max_age),
            },
        })
    }
}
