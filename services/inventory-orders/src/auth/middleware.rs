//! Check the required role before dispatching protected routes (L24).

use super::jwt::bearer_token;
use super::{AuthError, JwtVerifier, jwt::AccessTokenClaims};
use crate::domain::{CustomerId, HoldReadScope};
use axum::{
    extract::State,
    middleware::Next,
    response::{IntoResponse, Response},
};

const PROVISIONER_ROLE: &str = "INVENTORY_PROVISIONER";

#[derive(Clone)]
pub(crate) struct AuthenticatedCustomer(pub(crate) CustomerId);

/// Authenticates customer requests before dispatching to the handler (L02).
pub(crate) async fn require_customer(
    State(verifier): State<JwtVerifier>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Err(problem) = crate::http::extract::version(request.headers()) {
        return problem.into_response();
    }

    match verifier.authenticate_customer(request.headers()).await {
        Ok(subject) => {
            let Some(customer_id) = CustomerId::new(subject) else {
                return AuthError::InvalidToken.into_response();
            };
            request
                .extensions_mut()
                .insert(AuthenticatedCustomer(customer_id));
            next.run(request).await
        }
        Err(error) => error.into_response(),
    }
}

/// Grant administrators read access to holds and restrict customers to their own (L24).
pub(crate) async fn require_hold_reader(
    State(verifier): State<JwtVerifier>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Err(problem) = crate::http::extract::version(request.headers()) {
        return problem.into_response();
    }
    let Some(token) = bearer_token(request.headers()) else {
        return AuthError::MissingToken.into_response();
    };
    let claims = match verifier.verify(token).await {
        Ok(claims) => claims,
        Err(error) => return error.into_response(),
    };
    let Some(subject) = claims.sub.filter(|id| !id.trim().is_empty()) else {
        return AuthError::InvalidToken.into_response();
    };
    let roles = claims.realm_access.roles;
    let scope = if roles.iter().any(|role| role == "ADMIN") {
        HoldReadScope::All
    } else if roles.iter().any(|role| role == "CUSTOMER") {
        let Some(customer) = CustomerId::new(subject) else {
            return AuthError::InvalidToken.into_response();
        };
        HoldReadScope::Own(customer)
    } else {
        return AuthError::Forbidden("Missing customer or administrator role").into_response();
    };

    request.extensions_mut().insert(scope);
    next.run(request).await
}

/// Requires a valid access token with the inventory provisioner role before forwarding the request.
/// Failures are reported as problem documents and rendered by the shared problem middleware.
pub(crate) async fn require_inventory_provisioner(
    State(verifier): State<JwtVerifier>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let Some(token) = bearer_token(request.headers()) else {
        return AuthError::MissingToken.into_response();
    };

    let claims = match verifier.verify(token).await {
        Ok(claims) => claims,
        Err(error) => return error.into_response(),
    };

    if !has_inventory_provisioner_role(&claims) {
        return AuthError::Forbidden("Missing inventory provisioner role").into_response();
    }

    next.run(request).await
}

/// Checks whether the verified token includes the inventory provisioner role.
pub(super) fn has_inventory_provisioner_role(claims: &AccessTokenClaims) -> bool {
    claims
        .realm_access
        .roles
        .iter()
        .any(|role| role == PROVISIONER_ROLE)
}
