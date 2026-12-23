//! Check the required role before dispatching protected routes (L24).

use super::jwt::bearer_token;
use super::{AuthError, JwtVerifier, jwt::AccessTokenClaims};
use crate::domain::{CustomerId, ReadScope};
use crate::sales::service::SalesScope;
use axum::{
    extract::State,
    middleware::Next,
    response::{IntoResponse, Response},
};

const PROVISIONER_ROLE: &str = "INVENTORY_PROVISIONER";
const TICKETING_CLIENT: &str = "ticketing-service";
const TICKET_CONTEXT_ROLE: &str = "TICKET_CONTEXT_READER";

#[derive(Clone)]
pub(crate) struct AuthenticatedCustomer(pub(crate) CustomerId);

/// Authenticates customer requests before dispatching to the handler (L02).
pub(crate) async fn require_customer(
    State(verifier): State<JwtVerifier>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Err(problem) = crate::http::headers::version(request.headers()) {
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

/// Preserve the verified subject for administrator-initiated writes (L24).
#[derive(Clone)]
pub(crate) struct VerifiedAdmin(pub(crate) String);

/// Allow administrators to read any hold or order. Customers can read only their own (L24).
pub(crate) async fn require_customer_or_admin(
    State(verifier): State<JwtVerifier>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Err(problem) = crate::http::headers::version(request.headers()) {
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
        request.extensions_mut().insert(VerifiedAdmin(subject));
        ReadScope::All
    } else if roles.iter().any(|role| role == "CUSTOMER") {
        let Some(customer) = CustomerId::new(subject) else {
            return AuthError::InvalidToken.into_response();
        };
        ReadScope::Own(customer)
    } else {
        return AuthError::Forbidden("Missing customer or administrator role").into_response();
    };

    request.extensions_mut().insert(scope);
    next.run(request).await
}

/// Allows organisers and administrators to read sales summaries (L24).
///
/// Organisers are restricted to sessions belonging to their JWT subject.
/// Administrators can access all sessions.
pub(crate) async fn require_organiser_or_admin(
    State(verifier): State<JwtVerifier>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Err(problem) = crate::http::headers::version(request.headers()) {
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
        SalesScope::All
    } else if roles.iter().any(|role| role == "ORGANIZER") {
        SalesScope::Organiser(subject)
    } else {
        return AuthError::Forbidden("Missing organiser or administrator role").into_response();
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

// -----------------------------------------------------------------------------
// Ticketing service authorisation (L23, L24)
// -----------------------------------------------------------------------------

/// Restricts order context lookup to the authorised Ticketing client.
pub(crate) async fn require_ticketing_service(
    State(verifier): State<JwtVerifier>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Err(problem) = crate::http::headers::version(request.headers()) {
        return problem.into_response();
    }

    let Some(token) = bearer_token(request.headers()) else {
        return AuthError::MissingToken.into_response();
    };

    let claims = match verifier.verify(token).await {
        Ok(claims) => claims,
        Err(error) => return error.into_response(),
    };

    if !is_ticketing_service(&claims) {
        return AuthError::Forbidden("Ticketing service access required").into_response();
    }

    next.run(request).await
}

/// Checks both the authorised client and its dedicated service role.
pub(super) fn is_ticketing_service(claims: &AccessTokenClaims) -> bool {
    claims.azp.as_deref() == Some(TICKETING_CLIENT)
        && claims
            .realm_access
            .roles
            .iter()
            .any(|role| role == TICKET_CONTEXT_ROLE)
}
