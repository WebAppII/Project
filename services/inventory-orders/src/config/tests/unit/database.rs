use super::super::*;

#[test]
fn a_missing_database_url_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[]).unwrap_err();

    // Assert
    assert_eq!(
        error,
        ConfigError(vec!["DATABASE_URL is required".to_owned()])
    );
}

#[test]
fn a_blank_database_url_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[("DATABASE_URL", "   ")]).unwrap_err();

    // Assert
    assert_eq!(
        error,
        ConfigError(vec!["DATABASE_URL is required".to_owned()])
    );
}

#[test]
fn pool_timeout_can_be_one_millisecond_below_request_timeout() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let config = config(&[
        DATABASE,
        ("DB_ACQUIRE_TIMEOUT_MS", "3999"),
        ("REQUEST_TIMEOUT_MS", "4000"),
    ])
    .unwrap();

    // Assert
    assert_eq!(config.database.acquire_timeout, Duration::from_millis(3999));
}

#[test]
fn database_credentials_are_redacted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE]).unwrap();

    // Assert
    assert!(!format!("{cfg:?}").contains("secret"));
    assert!(!format!("{:?}", cfg.database).contains("secret"));
}

#[test]
fn database_settings_can_be_overridden() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[
        ("DATABASE_URL", "postgresql://db/inventory"),
        ("DB_MAX_CONNECTIONS", "20"),
        ("DB_MAX_LIFETIME_SECS", "600"),
        ("DB_ACQUIRE_TIMEOUT_MS", "500"),
        ("REQUEST_TIMEOUT_MS", "2000"),
    ])
    .unwrap();

    // Assert
    assert_eq!(cfg.database.url, "postgresql://db/inventory");
    assert_eq!(cfg.database.max_connections, 20);
    assert_eq!(cfg.database.max_lifetime, Duration::from_secs(600));
    assert_eq!(cfg.database.acquire_timeout, Duration::from_millis(500));
    assert_eq!(cfg.request_timeout, Duration::from_millis(2000));
}

#[test]
fn equal_pool_timeout_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[
        DATABASE,
        ("DB_ACQUIRE_TIMEOUT_MS", "4000"),
        ("REQUEST_TIMEOUT_MS", "4000"),
    ])
    .unwrap_err();

    // Assert
    assert!(
        error
            .to_string()
            .contains("DB_ACQUIRE_TIMEOUT_MS must be lower than REQUEST_TIMEOUT_MS")
    );
}

#[test]
fn longer_pool_timeout_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[
        DATABASE,
        ("DB_ACQUIRE_TIMEOUT_MS", "4001"),
        ("REQUEST_TIMEOUT_MS", "4000"),
    ])
    .unwrap_err();

    // Assert
    assert!(
        error
            .to_string()
            .contains("DB_ACQUIRE_TIMEOUT_MS must be lower than REQUEST_TIMEOUT_MS")
    );
}

#[test]
fn too_many_connections_are_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("DB_MAX_CONNECTIONS", "101")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("DB_MAX_CONNECTIONS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn maximum_lifetime_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("DB_MAX_LIFETIME_SECS", "86400")]).unwrap();

    // Assert
    assert_eq!(cfg.database.max_lifetime, Duration::from_secs(86400));
}

#[test]
fn zero_lifetime_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("DB_MAX_LIFETIME_SECS", "0")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("DB_MAX_LIFETIME_SECS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn excessive_lifetime_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("DB_MAX_LIFETIME_SECS", "86401")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("DB_MAX_LIFETIME_SECS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn invalid_lifetime_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("DB_MAX_LIFETIME_SECS", "invalid")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("DB_MAX_LIFETIME_SECS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn invalid_database_url_does_not_expose_credentials() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[("DATABASE_URL", "mysql://user:secret@db")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("DATABASE_URL"));
    assert!(!error.to_string().contains("secret"));
    assert!(!format!("{error:?}").contains("secret"));
}
