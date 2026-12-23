//! Cache Keycloak signing keys and refresh them during rotation (L23).

use super::{AuthError, JwtVerifier};
use jsonwebtoken::DecodingKey;
use serde::Deserialize;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

// -----------------------------------------------------------------------------
// Cache configuration
// -----------------------------------------------------------------------------

const TTL: Duration = Duration::from_secs(60);

// Limit refreshes across all unknown key IDs for this verifier.
const COOLDOWN: Duration = Duration::from_secs(5);

// -----------------------------------------------------------------------------
// Public signing keys
// -----------------------------------------------------------------------------

pub(super) struct CachedKeys {
    pub(super) fetched_at: Instant,
    pub(super) keys: HashMap<String, (String, String)>,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<serde_json::Value>,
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

// -----------------------------------------------------------------------------
// Key selection and cache lookup
// -----------------------------------------------------------------------------

impl CachedKeys {
    // Decode entries independently so unsupported keys cannot discard
    // valid RSA signing keys in the same document (RFC 7517, section 5).
    fn from_document(doc: Jwks) -> Self {
        let keys = doc
            .keys
            .into_iter()
            .filter_map(|raw| serde_json::from_value::<Jwk>(raw).ok())
            .filter(|key| {
                key.kty == "RSA"
                    && !key.kid.trim().is_empty()
                    && !key.n.is_empty()
                    && !key.e.is_empty()
                    && key.alg.as_deref().is_none_or(|alg| alg == "RS256")
                    && key.key_use.as_deref().is_none_or(|usage| usage == "sig")
            })
            .map(|key| (key.kid, (key.n, key.e)))
            .collect();

        Self {
            fetched_at: Instant::now(),
            keys,
        }
    }

    /// Selects the public key identified by the JWT kid header (L23).
    fn key(&self, kid: &str) -> Result<DecodingKey, AuthError> {
        let (n, e) = self.keys.get(kid).ok_or(AuthError::InvalidToken)?;

        DecodingKey::from_rsa_components(n, e).map_err(|_| AuthError::Unavailable)
    }

    /// Returns None when the cache needs refreshing.
    fn lookup(&self, kid: &str) -> Option<Result<DecodingKey, AuthError>> {
        let age = self.fetched_at.elapsed();

        if age >= TTL || (age >= COOLDOWN && !self.keys.contains_key(kid)) {
            return None;
        }

        Some(self.key(kid))
    }
}

// -----------------------------------------------------------------------------
// JWKS retrieval and refresh coordination
// -----------------------------------------------------------------------------

impl JwtVerifier {
    async fn cached_key(&self, kid: &str) -> Option<Result<DecodingKey, AuthError>> {
        self.keys.read().await.as_ref()?.lookup(kid)
    }

    /// Retrieves the current public signing keys from Keycloak (L23).
    async fn refresh_keys(&self) -> Result<CachedKeys, AuthError> {
        let response = self
            .http
            .get(&self.jwks_url)
            .send()
            .await
            .map_err(|_| AuthError::Unavailable)?;

        if !response.status().is_success() {
            return Err(AuthError::Unavailable);
        }

        let doc = response
            .json::<Jwks>()
            .await
            .map_err(|_| AuthError::Unavailable)?;

        Ok(CachedKeys::from_document(doc))
    }

    /// Reuses cached signing keys and coordinates concurrent refreshes (L23).
    pub(super) async fn decoding_key(&self, kid: &str) -> Result<DecodingKey, AuthError> {
        if let Some(result) = self.cached_key(kid).await {
            return result;
        }

        // Another request may have refreshed the cache while we waited.
        let mut last_attempt = self.refresh_lock.lock().await;

        if let Some(result) = self.cached_key(kid).await {
            return result;
        }

        if last_attempt.is_some_and(|time| time.elapsed() < COOLDOWN) {
            return Err(AuthError::Unavailable);
        }

        // Record the attempt before I/O, including failed or cancelled requests.
        *last_attempt = Some(Instant::now());

        let fresh = self.refresh_keys().await?;
        let result = fresh.key(kid);

        *self.keys.write().await = Some(fresh);

        result
    }
}

// -----------------------------------------------------------------------------
// JWKS unit tests
// -----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mixed_key_types_preserve_the_rsa_signing_key() {
        // Arrange
        let mut doc = crate::auth::tests::jwks();

        doc["keys"].as_array_mut().unwrap().push(json!({
            "kid": "other",
            "kty": "EC",
            "crv": "P-256",
            "x": "abc",
            "y": "def"
        }));

        // Act
        let cache = CachedKeys::from_document(serde_json::from_value(doc).unwrap());

        // Assert
        assert!(cache.key("test-key").is_ok());
        assert!(!cache.keys.contains_key("other"));
    }

    #[test]
    fn unknown_key_can_trigger_refresh_before_expiry() {
        // Arrange (inline inputs or shared fixtures)

        // Act
        let cache = CachedKeys {
            fetched_at: Instant::now() - Duration::from_secs(10),
            keys: HashMap::new(),
        };

        // Assert
        assert!(cache.lookup("new-key").is_none());
    }
}
