use super::super::*;

#[test]
fn minimum_port_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("PORT", "1")]).unwrap();

    // Assert
    assert_eq!(cfg.port, 1);
}

#[test]
fn custom_port_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("PORT", "9000")]).unwrap();

    // Assert
    assert_eq!(cfg.port, 9000);
}

#[test]
fn maximum_port_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("PORT", "65535")]).unwrap();

    // Assert
    assert_eq!(cfg.port, 65535);
}

#[test]
fn port_above_u16_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("PORT", "65536")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("PORT"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn request_timeout_can_be_overridden() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("REQUEST_TIMEOUT_MS", "5000")]).unwrap();

    // Assert
    assert_eq!(cfg.request_timeout, Duration::from_millis(5000));
}
