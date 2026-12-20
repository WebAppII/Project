//! Keycloak access token verification and route-level authorisation (L23, L24).

mod error;
mod jwks;
mod jwt;
mod middleware;

pub(crate) use error::AuthError;
pub(crate) use jwt::JwtVerifier;
pub(crate) use middleware::{
    AuthenticatedCustomer, require_customer, require_hold_reader, require_inventory_provisioner,
};

#[cfg(test)]
pub(crate) mod tests;
