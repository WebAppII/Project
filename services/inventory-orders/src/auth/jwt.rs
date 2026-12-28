//! Verify the signature and claims before trusting the caller identity (L23).

use super::{AuthError, jwks::CachedKeys};
use crate::config::KeycloakConfig;
use axum::http::{HeaderMap, header};
use jsonwebtoken::{Algorithm, Validation, decode, decode_header};
use serde::Deserialize;
use std::{sync::Arc, time::Instant};
use tokio::sync::{Mutex, RwLock};

#[derive(Clone)]
pub(crate) struct JwtVerifier {
    issuer: String,
    pub(super) jwks_url: String,
    audience: String,
    pub(super) http: reqwest::Client,
    pub(super) keys: Arc<RwLock<Option<CachedKeys>>>,
    pub(super) refresh_lock: Arc<Mutex<Option<Instant>>>,
}

#[derive(Deserialize)]
pub(super) struct AccessTokenClaims {
    #[serde(default)]
    pub(super) realm_access: RealmAccess,
    #[serde(default)]
    pub(super) sub: Option<String>,
    /// Identifies the client to which Keycloak issued the token (L23, L24).
    #[serde(default)]
    pub(super) azp: Option<String>,
}

#[derive(Deserialize, Default)]
pub(super) struct RealmAccess {
    #[serde(default)]
    pub(super) roles: Vec<String>,
}

impl JwtVerifier {
    /// Configures the JWT verifier from the validated Keycloak issuer, JWKS URL, and expected audience.
    pub(crate) fn new(config: &KeycloakConfig) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            // Bound key retrieval within the HTTP request budget (L13).
            .timeout(config.jwks_timeout)
            .build()?;

        Ok(Self {
            issuer: config.issuer.clone(),
            jwks_url: config.jwks_url.clone(),
            audience: config.audience.clone(),
            http,
            keys: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(None)),
        })
    }

    /// Verifies the access token, checks the customer role, and returns the customer ID.
    pub(crate) async fn authenticate_customer(
        &self,
        headers: &axum::http::HeaderMap,
    ) -> Result<String, AuthError> {
        let token = bearer_token(headers).ok_or(AuthError::MissingToken)?;
        let claims = self.verify(token).await?;
        let customer_id = claims
            .sub
            .filter(|id| !id.trim().is_empty())
            .ok_or(AuthError::InvalidToken)?;

        if !claims
            .realm_access
            .roles
            .iter()
            .any(|role| role == "CUSTOMER")
        {
            return Err(AuthError::Forbidden("Missing customer role"));
        }

        Ok(customer_id)
    }

    /// Verifies the JWT signature using a cached JWKS key selected by `kid`.
    /// Checks issuer, audience, expiry, and the not-before time when `nbf` is present (L23).
    pub(super) async fn verify(&self, token: &str) -> Result<AccessTokenClaims, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::InvalidToken);
        }

        let kid = header
            .kid
            .filter(|kid| !kid.trim().is_empty())
            .ok_or(AuthError::InvalidToken)?;
        let key = self.decoding_key(&kid).await?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_required_spec_claims(&["exp", "iss", "aud"]);
        validation.validate_nbf = true;
        validation.set_issuer(&[self.issuer.as_str()]);
        validation.set_audience(&[self.audience.as_str()]);

        decode::<AccessTokenClaims>(token, &key, &validation)
            .map(|data| data.claims)
            .map_err(|_| AuthError::InvalidToken)
    }
}

/// Extracts the token from the Authorization header when it uses the Bearer scheme.
pub(super) fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("Bearer") && !token.trim().is_empty() {
        Some(token.trim())
    } else {
        None
    }
}
