//! Verifies Keycloak access tokens using cached public keys and checks caller roles.

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    env,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};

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
        let token = bearer_token(headers).ok_or(AuthError::Unauthorized)?;
        let claims = self.verify(token).await?;
        let customer_id = claims
            .sub
            .filter(|id| !id.trim().is_empty())
            .ok_or(AuthError::Unauthorized)?;

        if !claims
            .realm_access
            .roles
            .iter()
            .any(|role| role == "CUSTOMER")
        {
            return Err(AuthError::Forbidden);
        }

        Ok(customer_id)
    }

    /// Verifies the token signature and checks its issuer, audience, and expiry.
    async fn verify(&self, token: &str) -> Result<AccessTokenClaims, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::Unauthorized)?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::Unauthorized);
        }

        let kid = header.kid.ok_or(AuthError::Unauthorized)?;
        let key = self.decoding_key(&kid).await?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[self.issuer.as_str()]);
        validation.set_audience(&[self.audience.as_str()]);

        decode::<AccessTokenClaims>(token, &key, &validation)
            .map(|data| data.claims)
            .map_err(|_| AuthError::Unauthorized)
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
                        .unwrap_or(Err(AuthError::Unauthorized));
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
                        .unwrap_or(Err(AuthError::Unauthorized));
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
            .unwrap_or(Err(AuthError::Unauthorized))
    }
}

/// Requires a valid access token with the inventory provisioner role before forwarding the request.
pub async fn require_inventory_provisioner(
    State(verifier): State<JwtVerifier>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let instance = request.uri().path();

    let Some(token) = bearer_token(request.headers()) else {
        return AuthError::Unauthorized.into_problem_response(instance);
    };

    let claims = match verifier.verify(token).await {
        Ok(claims) => claims,
        Err(error) => return error.into_problem_response(instance),
    };

    if !has_inventory_provisioner_role(&claims) {
        return AuthError::Forbidden.into_problem_response(instance);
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
    Unauthorized,
    Forbidden,
    Unavailable,
}

impl AuthError {
    /// Builds a problem response using the request path and adds a Bearer challenge for 401 errors.
    fn into_problem_response(self, instance: &str) -> Response {
        let (status, code, detail) = match self {
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "Invalid or missing bearer token",
            ),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "FORBIDDEN",
                "Missing inventory provisioner role",
            ),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVICE_UNAVAILABLE",
                "Identity provider unavailable",
            ),
        };

        let mut response = (
            status,
            [(header::CONTENT_TYPE, "application/problem+json")],
            Json(json!({
                "type": "about:blank",
                "title": status.canonical_reason().unwrap_or("Request failed"),
                "status": status.as_u16(),
                "code": code,
                "instance": instance,
                "detail": detail
            })),
        )
            .into_response();

        if status == StatusCode::UNAUTHORIZED {
            response.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
        }

        response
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
