//! Authentication failures and Bearer challenges (L13, L24).

use crate::error::{self, Problem};
use axum::response::{IntoResponse, Response};

/// Describes failures when verifying an access token or checking a caller's role.
#[derive(Debug)]
pub(crate) enum AuthError {
    /// No bearer token in the request.
    MissingToken,
    /// A token is present but its signature, issuer, audience, expiry or subject is not valid.
    InvalidToken,
    /// The token is valid but lacks the role the operation requires.
    Forbidden(&'static str),
    /// The signing keys could not be fetched from Keycloak.
    Unavailable,
}

/// Challenges sent with authentication failures, with the RFC 6750 §3.1 error codes
/// (the same values Spring Security sends from Catalogue).
const INVALID_TOKEN_CHALLENGE: &str =
    r#"Bearer error="invalid_token", error_description="The access token is invalid or expired""#;
const INSUFFICIENT_SCOPE_CHALLENGE: &str = r#"Bearer error="insufficient_scope", error_description="The request requires higher privileges than provided by the access token.""#;

impl From<AuthError> for Problem {
    /// Maps an authentication or authorisation failure to its problem class and challenge.
    fn from(error: AuthError) -> Self {
        match error {
            // RFC 6750 §3.1: a request without credentials gets a bare challenge, with no error code
            AuthError::MissingToken => {
                Problem::new(&error::UNAUTHORIZED, "A bearer token is required")
                    .with_challenge("Bearer")
            }
            AuthError::InvalidToken => Problem::new(
                &error::UNAUTHORIZED,
                "The bearer token is invalid or expired",
            )
            .with_challenge(INVALID_TOKEN_CHALLENGE),
            AuthError::Forbidden(detail) => {
                Problem::new(&error::FORBIDDEN, detail).with_challenge(INSUFFICIENT_SCOPE_CHALLENGE)
            }
            AuthError::Unavailable => Problem::new(
                &error::IDENTITY_PROVIDER_UNAVAILABLE,
                "Identity provider unavailable",
            ),
        }
    }
}

impl IntoResponse for AuthError {
    /// Renders the failure through the shared problem middleware.
    fn into_response(self) -> Response {
        Problem::from(self).into_response()
    }
}
