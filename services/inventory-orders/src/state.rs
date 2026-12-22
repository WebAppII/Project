//! Shared application state for Axum handlers (L10).

use crate::auth::JwtVerifier;
use sqlx::PgPool;

/// The router wraps this state in `Arc` so handlers can share it through
/// Axum's `State` extractor (L08, L10).
pub(crate) struct App {
    pub(crate) leases: Option<crate::holds::leases::Leases>,
    pub(crate) db: PgPool,
    pub(crate) verifier: JwtVerifier,
}
