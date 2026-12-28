use super::super::*;

#[test]
fn startup_configuration_debug_lists_each_error_on_its_own_line() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = ConfigError(vec![
        "DATABASE_URL is required".into(),
        "PORT is invalid".into(),
    ]);

    // Assert
    assert_eq!(
        format!("{error:?}"),
        "invalid configuration\n  - DATABASE_URL is required\n  - PORT is invalid\n"
    );
}

#[test]
fn every_invalid_variable_is_reported_at_once() {
    // Arrange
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

    let mut names: Vec<&str> = error
        .0
        .iter()
        .map(|line| line.split(' ').next().unwrap())
        .collect();

    // Act
    names.sort_unstable();

    // Assert
    assert_eq!(
        names,
        [
            "CORS_ALLOWED_ORIGINS",
            "CORS_ALLOWED_ORIGINS",
            "CORS_MAX_AGE_SECONDS",
            "DATABASE_URL",
            "DB_MAX_CONNECTIONS",
            "KEYCLOAK_AUDIENCE",
            "KEYCLOAK_ISSUER_URI",
            "PORT",
            "REQUEST_TIMEOUT_MS",
        ]
    );
}

#[test]
fn display_lists_errors_on_one_line() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = ConfigError(vec![
        "PORT must be valid".into(),
        "DATABASE_URL is required".into(),
    ]);

    // Assert
    assert_eq!(
        error.to_string(),
        "invalid configuration: PORT must be valid; DATABASE_URL is required"
    );
}
