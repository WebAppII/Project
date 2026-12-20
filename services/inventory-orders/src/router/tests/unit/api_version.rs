//! API version selection (L11).
use crate::http::extract::version;
use axum::http::{HeaderMap, HeaderValue};

#[test]
fn accepts_an_omitted_api_version() {
    assert!(version(&HeaderMap::new()).is_ok());
}

#[test]
fn accepts_api_version_one() {
    let mut supported = HeaderMap::new();
    supported.insert("x-api-version", HeaderValue::from_static("1.0"));
    assert!(version(&supported).is_ok());
}

#[test]
fn rejects_an_unsupported_api_version() {
    let mut unsupported = HeaderMap::new();
    unsupported.insert("x-api-version", HeaderValue::from_static("2.0"));
    assert!(version(&unsupported).is_err());
}
