//! Tests for startup configuration, validation and error reporting (L06, L10).
//!
//! Most tests use a HashMap to simulate environment variables.
//! One test uses a child process to verify real environment variable
//! loading without interfering with other tests (L21).

use super::validation::valid_origin_pattern;
use super::*;
use std::collections::HashMap;

// -----------------------------------------------------------------------------
// Test data and configuration helper
// -----------------------------------------------------------------------------

const DATABASE: (&str, &str) = ("DATABASE_URL", "postgres://user:secret@db:5432/inventory");

fn config(variables: &[(&str, &str)]) -> Result<Config, ConfigError> {
    let variables: HashMap<String, String> = variables
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    Config::from_lookup(|name| variables.get(name).cloned())
}

// -----------------------------------------------------------------------------
// Defaults and overrides
// -----------------------------------------------------------------------------

#[test]
fn only_the_database_url_is_required_and_the_rest_has_defaults() {
    let config = config(&[DATABASE]).unwrap();

    assert_eq!(config.port, 8082);
    assert_eq!(config.database.max_connections, 12);
    assert_eq!(config.database.max_lifetime, Duration::from_secs(1800));
    assert_eq!(config.database.acquire_timeout, Duration::from_millis(3000));
    assert_eq!(config.request_timeout, Duration::from_millis(4000));
    assert_eq!(
        config.keycloak.issuer,
        "http://localhost:8080/realms/ticketing"
    );
    assert_eq!(
        config.keycloak.jwks_url,
        "http://localhost:8080/realms/ticketing/protocol/openid-connect/certs"
    );
    assert_eq!(config.keycloak.audience, "inventory-orders");
    assert_eq!(config.keycloak.jwks_timeout, Duration::from_secs(1));
    assert_eq!(
        config.cors.allowed_origins,
        ["http://localhost:3000", "http://127.0.0.1:3000"]
    );
    assert_eq!(config.cors.max_age, Duration::from_secs(3600));
}

#[test]
fn database_http_keycloak_and_cors_settings_can_be_overridden() {
    let config = config(&[
        ("DATABASE_URL", "postgresql://db/inventory"),
        ("PORT", "9000"),
        ("DB_MAX_CONNECTIONS", "20"),
        ("DB_MAX_LIFETIME_SECS", "600"),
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
    assert_eq!(config.database.max_lifetime, Duration::from_secs(600));
    assert_eq!(config.database.acquire_timeout, Duration::from_millis(500));
    assert_eq!(config.request_timeout, Duration::from_millis(2000));
    assert_eq!(config.keycloak.issuer, "https://id.example.com/realms/t");
    assert_eq!(config.keycloak.jwks_url, "http://keycloak:8080/certs");
    assert_eq!(config.keycloak.audience, "inventory");
    assert_eq!(config.cors.allowed_origins, vec!["https://app.example.com"]);
    assert_eq!(config.cors.max_age, Duration::from_secs(17));
}

// -----------------------------------------------------------------------------
// Logging configuration
// -----------------------------------------------------------------------------

#[test]
fn logging_configuration_is_validated_at_startup() {
    use crate::logging::LogFormat;
    let defaults = config(&[DATABASE]).unwrap();
    assert_eq!(defaults.log_format, LogFormat::Pretty);

    let production = config(&[DATABASE, ("LOG_FORMAT", "json"), ("RUST_LOG", "warn")]).unwrap();
    assert_eq!(production.log_format, LogFormat::Json);
    assert!(production.log_filter.to_string().contains("warn"));

    assert!(config(&[DATABASE, ("LOG_FORMAT", "invalid")]).is_err());
    assert!(config(&[DATABASE, ("RUST_LOG", "sqlx=debug")]).is_err());
}

// -----------------------------------------------------------------------------
// Required settings and timeout budget
// -----------------------------------------------------------------------------

#[test]
fn a_missing_database_url_is_rejected() {
    let error = config(&[]).unwrap_err();

    assert_eq!(
        error,
        ConfigError(vec!["DATABASE_URL is required".to_owned()])
    );
}

#[test]
fn a_blank_database_url_is_rejected() {
    let error = config(&[("DATABASE_URL", "   ")]).unwrap_err();

    assert_eq!(
        error,
        ConfigError(vec!["DATABASE_URL is required".to_owned()])
    );
}

// Pool acquisition must leave time for the rest of the request (L13).
#[test]
fn pool_timeout_must_be_shorter_than_request_timeout() {
    for timeout in ["4000", "4001"] {
        let error = config(&[
            DATABASE,
            ("DB_ACQUIRE_TIMEOUT_MS", timeout),
            ("REQUEST_TIMEOUT_MS", "4000"),
        ])
        .unwrap_err();

        assert!(
            error.0[0].starts_with("DB_ACQUIRE_TIMEOUT_MS must be lower than REQUEST_TIMEOUT_MS")
        );
    }
}

#[test]
fn pool_timeout_can_be_one_millisecond_below_request_timeout() {
    let config = config(&[
        DATABASE,
        ("DB_ACQUIRE_TIMEOUT_MS", "3999"),
        ("REQUEST_TIMEOUT_MS", "4000"),
    ])
    .unwrap();

    assert_eq!(config.database.acquire_timeout, Duration::from_millis(3999));
}

// -----------------------------------------------------------------------------
// CORS origin parsing and validation
// -----------------------------------------------------------------------------

#[test]
fn blank_origin_entries_produce_an_empty_allowlist() {
    let config = config(&[DATABASE, ("CORS_ALLOWED_ORIGINS", " , , ")]).unwrap();

    assert!(config.cors.allowed_origins.is_empty());
}

#[test]
fn origin_patterns_need_a_scheme_and_a_host_without_path() {
    for valid in ["https://app.example.com", "http://localhost:3000"] {
        assert!(valid_origin_pattern(valid), "{valid}");
    }
    for invalid in [
        "*",
        "app.example.com",
        "https://",
        "https://a.com/",
        "https://*.a.com",
        "http://localhost:*",
        "https://example.com:*",
        "http://localhost:abc",
        "http://localhost:99999",
        "https://example.com?x=1",
        "https://user:password@example.com",
    ] {
        assert!(!valid_origin_pattern(invalid), "{invalid}");
    }
}

// -----------------------------------------------------------------------------
// Validation errors and formatting
// -----------------------------------------------------------------------------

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

// -----------------------------------------------------------------------------
// Process environment
// -----------------------------------------------------------------------------

#[test]
fn startup_configuration_reads_the_process_environment() {
    const CHILD: &str = "INVENTORY_CONFIG_TEST_CHILD";

    if std::env::var_os(CHILD).is_some() {
        let config = Config::from_env().expect("the child configuration should be valid");
        assert_eq!(config.database.url, DATABASE.1);
        assert_eq!(config.port, 18082);
        return;
    }

    // Run only this test in a child with a controlled environment.
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .arg("--exact")
        .arg("config::tests::startup_configuration_reads_the_process_environment")
        .env_clear()
        .env(CHILD, "1")
        .env(DATABASE.0, DATABASE.1)
        .env("PORT", "18082");

    // Preserve coverage reporting when the parent runs under instrumentation.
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
fn invalid_pool_lifetimes_are_rejected() {
    for value in ["0", "86401", "invalid"] {
        let error = config(&[DATABASE, ("DB_MAX_LIFETIME_SECS", value)]).unwrap_err();

        assert!(
            error
                .0
                .iter()
                .any(|e| e.starts_with("DB_MAX_LIFETIME_SECS "))
        );
    }
}

// -----------------------------------------------------------------------------
// Keycloak endpoints, timeout budget and credential redaction
// -----------------------------------------------------------------------------

#[test]
fn invalid_keycloak_endpoints_are_rejected() {
    for name in ["KEYCLOAK_ISSUER_URI", "KEYCLOAK_JWKS_URI"] {
        for value in [
            "https://",
            "http:///missing",
            "https://user:secret@example.com",
            "http://localhost:99999",
        ] {
            let error = config(&[DATABASE, (name, value)]).unwrap_err();
            assert!(error.to_string().contains(name));
            assert!(!error.to_string().contains("secret"));
        }
    }
}

#[test]
fn jwks_timeout_respects_the_request_budget() {
    for value in ["0", "4000", "4001", "invalid"] {
        let error = config(&[DATABASE, ("KEYCLOAK_JWKS_TIMEOUT_MS", value)]).unwrap_err();
        assert!(error.to_string().contains("KEYCLOAK_JWKS_TIMEOUT_MS"));
    }
    let cfg = config(&[DATABASE, ("KEYCLOAK_JWKS_TIMEOUT_MS", "3999")]).unwrap();
    assert_eq!(cfg.keycloak.jwks_timeout, Duration::from_millis(3999));
}

#[test]
fn database_credentials_are_redacted() {
    let cfg = config(&[DATABASE]).unwrap();
    assert!(!format!("{cfg:?}").contains("secret"));
    assert!(!format!("{:?}", cfg.database).contains("secret"));
}
