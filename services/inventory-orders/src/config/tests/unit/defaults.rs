use super::super::*;

#[test]
fn only_the_database_url_is_required_and_the_rest_has_defaults() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let config = config(&[DATABASE]).unwrap();

    // Assert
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
