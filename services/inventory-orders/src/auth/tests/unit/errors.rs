//! Authentication error mapping (L13).

use super::super::*;

#[test]
fn unavailable_authentication_error_maps_to_service_unavailable() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual = crate::auth::AuthError::Unavailable.into_response().status();

    // Assert
    assert_eq!(actual, StatusCode::SERVICE_UNAVAILABLE);
}
