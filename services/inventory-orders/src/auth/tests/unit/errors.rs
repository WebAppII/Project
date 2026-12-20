//! Authentication error mapping (L13).

use super::super::*;

#[test]
fn unavailable_authentication_error_maps_to_service_unavailable() {
    assert_eq!(
        crate::auth::AuthError::Unavailable.into_response().status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
}
