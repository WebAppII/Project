use super::super::*;

#[test]
fn default_format_is_pretty() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE]).unwrap();

    // Assert
    assert_eq!(cfg.log_format, LogFormat::Pretty);
}

#[test]
fn json_format_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("LOG_FORMAT", "json")]).unwrap();

    // Assert
    assert_eq!(cfg.log_format, LogFormat::Json);
}

#[test]
fn warn_filter_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("RUST_LOG", "warn")]).unwrap();

    // Assert
    assert!(cfg.log_filter.to_string().contains("warn"));
}

#[test]
fn invalid_format_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("LOG_FORMAT", "invalid")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("LOG_FORMAT"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn external_target_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("RUST_LOG", "sqlx=debug")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("RUST_LOG"));
    assert!(!error.to_string().contains("secret"));
}
