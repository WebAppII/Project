//! Keycloak access token verification and route-level authorisation (L23, L24).

mod error;
mod jwks;
mod jwt;
mod middleware;

pub(crate) use error::AuthError;
pub(crate) use jwt::JwtVerifier;
pub(crate) use middleware::{
    AuthenticatedCustomer, VerifiedAdmin, require_customer, require_customer_or_admin,
    require_inventory_provisioner, require_organiser_or_admin, require_ticketing_service,
};

#[cfg(test)]
pub(crate) mod tests;
