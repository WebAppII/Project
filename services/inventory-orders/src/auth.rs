//! Verifies Keycloak access tokens using cached public keys and checks caller roles.

use axum::{
    extract::State,
    http::{HeaderMap, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;
use std::{
    collections::HashMap,
    env,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};

use crate::error::{self, Problem};

const JWKS_CACHE_TTL: Duration = Duration::from_secs(60);
const PROVISIONER_ROLE: &str = "INVENTORY_PROVISIONER";

#[derive(Clone)]
pub struct JwtVerifier {
    issuer: String,
    jwks_url: String,
    audience: String,
    http: reqwest::Client,
    keys: Arc<RwLock<Option<CachedKeys>>>,
    refresh_lock: Arc<Mutex<()>>,
}

struct CachedKeys {
    fetched_at: Instant,
    keys: HashMap<String, (String, String)>,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kid: String,
    kty: String,
    #[serde(default)]
    alg: Option<String>,
    #[serde(rename = "use", default)]
    key_use: Option<String>,
    n: String,
    e: String,
}

#[derive(Deserialize)]
pub struct AccessTokenClaims {
    #[serde(default)]
    realm_access: RealmAccess,
    #[serde(default)]
    sub: Option<String>,
}

#[derive(Deserialize, Default)]
struct RealmAccess {
    #[serde(default)]
    roles: Vec<String>,
}

impl JwtVerifier {
    /// Configures the JWT verifier from the Keycloak issuer, JWKS URL, and expected audience.
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()?;

        Ok(Self {
            issuer: env::var("KEYCLOAK_ISSUER_URI")
                .unwrap_or_else(|_| "http://localhost:8080/realms/ticketing".to_owned()),
            jwks_url: env::var("KEYCLOAK_JWKS_URI").unwrap_or_else(|_| {
                "http://localhost:8080/realms/ticketing/protocol/openid-connect/certs".to_owned()
            }),
            audience: env::var("KEYCLOAK_AUDIENCE")
                .unwrap_or_else(|_| "inventory-orders".to_owned()),
            http,
            keys: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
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

    /// Verifies the token signature and checks its issuer, audience, and expiry.
    async fn verify(&self, token: &str) -> Result<AccessTokenClaims, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::InvalidToken);
        }

        let kid = header.kid.ok_or(AuthError::InvalidToken)?;
        let key = self.decoding_key(&kid).await?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[self.issuer.as_str()]);
        validation.set_audience(&[self.audience.as_str()]);

        decode::<AccessTokenClaims>(token, &key, &validation)
            .map(|data| data.claims)
            .map_err(|_| AuthError::InvalidToken)
    }

    /// Finds the public key matching the token's key ID and refreshes the cache when needed.
    async fn decoding_key(&self, kid: &str) -> Result<DecodingKey, AuthError> {
        {
            let cached = self.keys.read().await;
            if let Some(cache) = cached.as_ref() {
                if cache.fetched_at.elapsed() < JWKS_CACHE_TTL {
                    return cache
                        .keys
                        .get(kid)
                        .map(|(modulus, exponent)| {
                            DecodingKey::from_rsa_components(modulus, exponent)
                                .map_err(|_| AuthError::Unavailable)
                        })
                        .unwrap_or(Err(AuthError::InvalidToken));
                }
            }
        }

        let _refresh_guard = self.refresh_lock.lock().await;
        {
            let cached = self.keys.read().await;
            if let Some(cache) = cached.as_ref() {
                if cache.fetched_at.elapsed() < JWKS_CACHE_TTL {
                    return cache
                        .keys
                        .get(kid)
                        .map(|(modulus, exponent)| {
                            DecodingKey::from_rsa_components(modulus, exponent)
                                .map_err(|_| AuthError::Unavailable)
                        })
                        .unwrap_or(Err(AuthError::InvalidToken));
                }
            }
        }

        let response = self
            .http
            .get(&self.jwks_url)
            .send()
            .await
            .map_err(|_| AuthError::Unavailable)?;
        if !response.status().is_success() {
            return Err(AuthError::Unavailable);
        }
        let jwks = response
            .json::<Jwks>()
            .await
            .map_err(|_| AuthError::Unavailable)?;
        let keys = jwks
            .keys
            .into_iter()
            .filter(|key| {
                key.kty == "RSA"
                    && key.alg.as_deref().map_or(true, |alg| alg == "RS256")
                    && key
                        .key_use
                        .as_deref()
                        .map_or(true, |key_use| key_use == "sig")
            })
            .map(|key| (key.kid, (key.n, key.e)))
            .collect::<HashMap<_, _>>();

        let mut cached = self.keys.write().await;
        *cached = Some(CachedKeys {
            fetched_at: Instant::now(),
            keys,
        });
        cached
            .as_ref()
            .and_then(|cache| cache.keys.get(kid))
            .map(|(modulus, exponent)| {
                DecodingKey::from_rsa_components(modulus, exponent)
                    .map_err(|_| AuthError::Unavailable)
            })
            .unwrap_or(Err(AuthError::InvalidToken))
    }
}

/// Requires a valid access token with the inventory provisioner role before forwarding the request.
/// Failures are reported as [`Problem`]s and rendered by the shared problem middleware.
pub async fn require_inventory_provisioner(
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

/// Extracts the token from the Authorization header when it uses the Bearer scheme.
fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("Bearer") && !token.trim().is_empty() {
        Some(token.trim())
    } else {
        None
    }
}

/// Checks whether the verified token includes the inventory provisioner role.
fn has_inventory_provisioner_role(claims: &AccessTokenClaims) -> bool {
    claims
        .realm_access
        .roles
        .iter()
        .any(|role| role == PROVISIONER_ROLE)
}

/// Describes failures when verifying an access token or checking a caller's role.
#[derive(Debug)]
pub enum AuthError {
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

#[cfg(test)]
mod tests {
    use super::{AccessTokenClaims, RealmAccess, has_inventory_provisioner_role};

    /// Verifies that the provisioner role passes the role check and the customer role fails it.
    #[test]
    fn only_inventory_provisioner_role_is_accepted() {
        let authorized = AccessTokenClaims {
            realm_access: RealmAccess {
                roles: vec!["INVENTORY_PROVISIONER".to_owned()],
            },
            sub: None,
        };
        let customer = AccessTokenClaims {
            realm_access: RealmAccess {
                roles: vec!["CUSTOMER".to_owned()],
            },
            sub: None,
        };

        assert!(has_inventory_provisioner_role(&authorized));
        assert!(!has_inventory_provisioner_role(&customer));
    }
}
