use crate::{config::CorsConfig, cors::layer};

#[test]
fn default_configuration_enables_cors() {
    assert!(layer(&CorsConfig::default()).is_some());
}

#[test]
fn empty_origins_disable_cors() {
    let config = CorsConfig {
        allowed_origins: vec![],
        ..Default::default()
    };

    assert!(layer(&config).is_none());
}
