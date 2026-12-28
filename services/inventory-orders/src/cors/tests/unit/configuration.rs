use crate::{config::CorsConfig, cors::layer};

#[test]
fn default_configuration_enables_cors() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual = layer(&CorsConfig::default());

    // Assert
    assert!(actual.is_some());
}

#[test]
fn empty_origins_disable_cors() {
    // Arrange
    let config = CorsConfig {
        allowed_origins: vec![],
        ..Default::default()
    };

    // Act
    let actual = layer(&config);

    // Assert
    assert!(actual.is_none());
}
