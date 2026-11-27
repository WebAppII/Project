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
}

#[derive(Deserialize, Default)]
struct RealmAccess {
    #[serde(default)]
    roles: Vec<String>,
}

impl JwtVerifier {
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

pub async fn require_inventory_provisioner(
    State(verifier): State<JwtVerifier>,
    request: axum::extract::Request,
    next: Next,
) -> Result<Response, AuthError> {
    let token = bearer_token(request.headers()).ok_or(AuthError::Unauthorized)?;
    let claims = verifier.verify(token).await?;
    if !has_inventory_provisioner_role(&claims) {
        return Err(AuthError::Forbidden);
    }
    Ok(next.run(request).await)
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("Bearer") && !token.trim().is_empty() {
        Some(token.trim())
    } else {
        None
    }
}

fn has_inventory_provisioner_role(claims: &AccessTokenClaims) -> bool {
    claims
        .realm_access
        .roles
        .iter()
        .any(|role| role == PROVISIONER_ROLE)
}

#[derive(Debug)]
pub enum AuthError {
    Unauthorized,
    Forbidden,
    Unavailable,
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let (status, title) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "Invalid or missing bearer token"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "Missing inventory provisioner role"),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Identity provider unavailable",
            ),
        };
        let mut response = (
            status,
            Json(json!({
                "type": "about:blank",
                "title": title,
                "status": status.as_u16()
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

    #[test]
    fn only_inventory_provisioner_role_is_accepted() {
        let authorized = AccessTokenClaims {
            realm_access: RealmAccess {
                roles: vec!["INVENTORY_PROVISIONER".to_owned()],
            },
        };
        let customer = AccessTokenClaims {
            realm_access: RealmAccess {
                roles: vec!["CUSTOMER".to_owned()],
            },
        };

        assert!(has_inventory_provisioner_role(&authorized));
        assert!(!has_inventory_provisioner_role(&customer));
    }
}
