use super::super::*;

#[test]
fn keycloak_settings_can_be_overridden() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[
        DATABASE,
        ("KEYCLOAK_ISSUER_URI", "https://id.example.com/realms/t"),
        ("KEYCLOAK_JWKS_URI", "http://keycloak:8080/certs"),
        ("KEYCLOAK_AUDIENCE", "inventory"),
    ])
    .unwrap();

    // Assert
    assert_eq!(cfg.keycloak.issuer, "https://id.example.com/realms/t");
    assert_eq!(cfg.keycloak.jwks_url, "http://keycloak:8080/certs");
    assert_eq!(cfg.keycloak.audience, "inventory");
}

#[test]
fn issuer_rejects_empty_host() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_ISSUER_URI", "https://")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_ISSUER_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn issuer_rejects_missing_host() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_ISSUER_URI", "http:///missing")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_ISSUER_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn issuer_rejects_credentials() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[
        DATABASE,
        ("KEYCLOAK_ISSUER_URI", "https://user:secret@example.com"),
    ])
    .unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_ISSUER_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn issuer_rejects_invalid_port() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_ISSUER_URI", "http://localhost:99999")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_ISSUER_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn jwks_rejects_empty_host() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_JWKS_URI", "https://")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn jwks_rejects_missing_host() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_JWKS_URI", "http:///missing")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn jwks_rejects_credentials() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[
        DATABASE,
        ("KEYCLOAK_JWKS_URI", "https://user:secret@example.com"),
    ])
    .unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn jwks_rejects_invalid_port() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_JWKS_URI", "http://localhost:99999")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_URI"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn zero_jwks_timeout_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_JWKS_TIMEOUT_MS", "0")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_TIMEOUT_MS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn equal_jwks_timeout_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_JWKS_TIMEOUT_MS", "4000")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_TIMEOUT_MS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn longer_jwks_timeout_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_JWKS_TIMEOUT_MS", "4001")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_TIMEOUT_MS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn invalid_jwks_timeout_is_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = config(&[DATABASE, ("KEYCLOAK_JWKS_TIMEOUT_MS", "invalid")]).unwrap_err();

    // Assert
    assert!(error.to_string().contains("KEYCLOAK_JWKS_TIMEOUT_MS"));
    assert!(!error.to_string().contains("secret"));
}

#[test]
fn jwks_timeout_just_below_budget_is_accepted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let cfg = config(&[DATABASE, ("KEYCLOAK_JWKS_TIMEOUT_MS", "3999")]).unwrap();

    // Assert
    assert_eq!(cfg.keycloak.jwks_timeout, Duration::from_millis(3999));
}
