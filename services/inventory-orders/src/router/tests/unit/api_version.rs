//! API version selection (L11).
use crate::http::headers::version;
use axum::http::{HeaderMap, HeaderValue};

#[test]
fn accepts_an_omitted_api_version() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual = version(&HeaderMap::new());

    // Assert
    assert!(actual.is_ok());
}

#[test]
fn accepts_api_version_one() {
    // Arrange
    let mut supported = HeaderMap::new();

    // Act
    supported.insert("x-api-version", HeaderValue::from_static("1.0"));

    // Assert
    assert!(version(&supported).is_ok());
}

#[test]
fn rejects_an_unsupported_api_version() {
    // Arrange
    let mut unsupported = HeaderMap::new();

    // Act
    unsupported.insert("x-api-version", HeaderValue::from_static("2.0"));

    // Assert
    assert!(version(&unsupported).is_err());
}
