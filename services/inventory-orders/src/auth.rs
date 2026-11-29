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
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};

use crate::config::KeycloakConfig;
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
    /// Configures the JWT verifier from the validated Keycloak issuer, JWKS URL, and expected audience.
    pub(crate) fn new(config: &KeycloakConfig) -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()?;

        Ok(Self {
            issuer: config.issuer.clone(),
            jwks_url: config.jwks_url.clone(),
            audience: config.audience.clone(),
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

    /// Verifies the JWT signature using a cached JWKS key selected by `kid`.
    /// Checks issuer, audience, expiry, and the not-before time when `nbf` is present (L23).
    async fn verify(&self, token: &str) -> Result<AccessTokenClaims, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::InvalidToken)?;
        if header.alg != Algorithm::RS256 {
            return Err(AuthError::InvalidToken);
        }

        let kid = header.kid.ok_or(AuthError::InvalidToken)?;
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

    /// Finds the public key matching the token's key ID and refreshes the cache when needed.
    async fn decoding_key(&self, kid: &str) -> Result<DecodingKey, AuthError> {
        {
            let cached = self.keys.read().await;
            if let Some(cache) = cached.as_ref()
                && cache.fetched_at.elapsed() < JWKS_CACHE_TTL
            {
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

        let _refresh_guard = self.refresh_lock.lock().await;
        {
            let cached = self.keys.read().await;
            if let Some(cache) = cached.as_ref()
                && cache.fetched_at.elapsed() < JWKS_CACHE_TTL
            {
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
                    && key.alg.as_deref().is_none_or(|alg| alg == "RS256")
                    && key
                        .key_use
                        .as_deref()
                        .is_none_or(|key_use| key_use == "sig")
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

#[derive(Clone)]
pub(crate) struct AuthenticatedCustomer(pub(crate) String);

/// Authenticates customer requests before dispatching to the handler (L02).
pub(crate) async fn require_customer(
    State(verifier): State<JwtVerifier>,
    mut request: axum::extract::Request,
    next: Next,
) -> Response {
    if let Err(problem) = crate::version(request.headers()) {
        return problem.into_response();
    }

    match verifier.authenticate_customer(request.headers()).await {
        Ok(customer_id) => {
            request
                .extensions_mut()
                .insert(AuthenticatedCustomer(customer_id));
            next.run(request).await
        }
        Err(error) => error.into_response(),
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
pub(crate) mod tests {
    use super::{
        AccessTokenClaims, CachedKeys, JwtVerifier, RealmAccess, has_inventory_provisioner_role,
    };
    use axum::{
        Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::get,
    };
    use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
    use serde_json::{Value, json};
    use std::{
        collections::HashMap,
        sync::Arc,
        time::{Duration, Instant},
    };
    use tokio::{
        net::TcpListener,
        sync::{Mutex, RwLock, oneshot},
        task::JoinHandle,
    };

    const PRIVATE_KEY: &[u8] = b"-----BEGIN PRIVATE KEY-----\n\
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQC+dObQ8DfhYbUF\n\
WUJBKyBScGweI+3qRr6C0Jqz7XS5D+r831sLE69KOELRvRTazp6r7iSL4imbiVQh\n\
L4uOIlzEgHArCe/kMJ5ndNzv8DkH3EOHr2YJdRdozNgFLya7ibAtnVnQKk/aBUqu\n\
0GcsR6Rw+ZthruJI/lds7Y358kXv0RSL9lu9HgPWFfATfDFt3zMdU9EhFRepWb+J\n\
kZJqVW3hFiPPvMIWMz0KxasZ6w5hk8aiuFMT8/6jp7i+fdQRnukc2pqiOhUzDB93\n\
c2olbw7Z90T05aXzTipjypi5XfqIO3MLcPccYhGaQp9PU9zVDXIqbsWDk0EDwPZO\n\
HAhNVREfAgMBAAECggEADkNa9dLHnI1grSHeIFtGdGYO8sLmEmFx6wIMU+U4lJNo\n\
mb9wZgf3XKuR9XsfkLNglqei/QbW7tr9/e49mUthfyXPQKnh2Uj60+ygjyeCXeBU\n\
/lhYX+Tw99w/YUQCtpC9LO1XyIsip8U1rpnU4DANVJic1lfugmDp0zKHK2zFaAwz\n\
Q8feoLryguYBoNfiaBSZWlUaSYBZjQC86cRw2JLyfeqUR7g6jaCA9IjBh/IH4UMJ\n\
VjJphQ8ioy7HrMfBiznItfIfVeMqTnxS3zFRzqYW13McHyiqR6vpW94hbQiUK+0G\n\
jl1aJwqM+n4jQfgWebD5O5kT4Fz29uSp3GW1nzvJoQKBgQDsN7W1N6XLLGY8w+Wi\n\
D72C84hUVPBhswbBoav74jQ4wROuq2CPRMNcVHTDShZ2wsya+urZEFOv2YkuDsUs\n\
pS7xKXmRLDVSr2zbHrR5SqYX6XjJp5VNYYZZhVN5lf1okDPj0fUKIZBPS3M7dr7Q\n\
XSFp1tvyOCj7cL7sUuLTzHVgDQKBgQDOaB5O3Jk50YJl90FEDQXdSPZvTwf30lGj\n\
2g5YTe4jw1FqzH8hnOjA8eXEGRXnxkRtT/qOsm51ebgo25Cux3Bjn1vBEBKFFpNN\n\
wrl2zXABtVjy8UNV1u8x5ctYI+YJSLXaKGFmzezhjJ0ESKfNk0hOm6Rg4qJuRClu\n\
stkgN1v+2wKBgQDb3V68NfeTjNf8ZzouBgiXAqY6GHVF+qSnRhwWbw28Zbo0Mj/G\n\
GnLcVZ/4xdTy5Y4cEsDVGWVLoGcW/5h3Xai7v6bvgP6A39eqfIHvA5RlXWKYD+vg\n\
Ao5SdM6ltP4RfWdO/fXeYC86Hzg6eORSfNzE7r/6TFuY7fBHdz65dO0rYQKBgQCI\n\
/HL49dE/nTuEvrdzGY2F0lGzh+kK4WvLagHRO09MLunPDo9lWITk4OYT4m42V9C8\n\
F7N7lxJWJwVBII+CX9zIUVAM7sTLzTLQDecW4LtwdtHk0phU1QQEwrTU92ZJTRdc\n\
BSa3mv2Wp8Lhv/KWLiRz/zn2DxOsSNKSpGITzongtwKBgCkA7ikMNJq5PhSNyHVg\n\
l+bwlYF4nhF5rklCTptf+K94f1qnshpTCf0qHYBEEaDTDodhSZcLQ0WWdhC1Z+ZS\n\
X30sT+bEAMlE/OKTViCfqXmf5b/aU9smCa3WTd+lA4ivdKtJDmh3sJ18bET4OPOB\n\
vPRCOpQ/3pttHlRJhYEupvXZ\n\
-----END PRIVATE KEY-----";
    const MODULUS: &str = "vnTm0PA34WG1BVlCQSsgUnBsHiPt6ka-gtCas-10uQ_q_N9bCxOvSjhC0b0U2s6eq-4ki-Ipm4lUIS-LjiJcxIBwKwnv5DCeZ3Tc7_A5B9xDh69mCXUXaMzYBS8mu4mwLZ1Z0CpP2gVKrtBnLEekcPmbYa7iSP5XbO2N-fJF79EUi_ZbvR4D1hXwE3wxbd8zHVPRIRUXqVm_iZGSalVt4RYjz7zCFjM9CsWrGesOYZPGorhTE_P-o6e4vn3UEZ7pHNqaojoVMwwfd3NqJW8O2fdE9OWl804qY8qYuV36iDtzC3D3HGIRmkKfT1Pc1Q1yKm7Fg5NBA8D2ThwITVURHw";
    const ISSUER: &str = "https://issuer.example";

    struct TestServer {
        shutdown: oneshot::Sender<()>,
        task: JoinHandle<()>,
    }

    impl TestServer {
        async fn stop(self) {
            self.shutdown
                .send(())
                .expect("JWKS server is still running");
            self.task
                .await
                .expect("JWKS server should shut down cleanly");
        }
    }

    async fn serve_jwks(body: Value, status: StatusCode) -> (String, TestServer) {
        async fn response(
            State((status, body)): State<(StatusCode, Value)>,
        ) -> (StatusCode, Json<Value>) {
            (status, Json(body))
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new()
            .route("/", get(response))
            .with_state((status, body));
        let (shutdown, shutdown_rx) = oneshot::channel();
        let server = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await
                .unwrap();
        });
        (
            format!("http://{address}/"),
            TestServer {
                shutdown,
                task: server,
            },
        )
    }

    fn verifier(jwks_url: String) -> JwtVerifier {
        JwtVerifier {
            issuer: ISSUER.to_owned(),
            jwks_url,
            audience: "inventory-orders".to_owned(),
            http: reqwest::Client::new(),
            keys: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
        }
    }

    fn jwks() -> Value {
        json!({"keys": [
            {"kid":"test-key","kty":"RSA","alg":"RS256","use":"sig","n":MODULUS,"e":"AQAB"},
            {"kid":"no-alg","kty":"RSA","n":MODULUS,"e":"AQAB"},
            {"kid":"no-use","kty":"RSA","alg":"RS256","n":MODULUS,"e":"AQAB"},
            {"kid":"wrong-type","kty":"EC","alg":"RS256","use":"sig","n":MODULUS,"e":"AQAB"},
            {"kid":"wrong-alg","kty":"RSA","alg":"RS512","use":"sig","n":MODULUS,"e":"AQAB"},
            {"kid":"wrong-use","kty":"RSA","alg":"RS256","use":"enc","n":MODULUS,"e":"AQAB"}
        ]})
    }

    fn token(
        roles: &[&str],
        subject: Option<&str>,
        algorithm: Algorithm,
        key_id: Option<&str>,
    ) -> String {
        let mut header = Header::new(algorithm);
        header.kid = key_id.map(str::to_owned);
        let signing_key = match algorithm {
            Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512 => {
                EncodingKey::from_secret(b"test-secret")
            }
            _ => EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
        };
        encode(
            &header,
            &json!({
                "iss": ISSUER,
                "aud": "inventory-orders",
                "exp": 2_000_000_000_u64,
                "sub": subject,
                "realm_access": {"roles": roles}
            }),
            &signing_key,
        )
        .unwrap()
    }

    fn bearer(value: &str) -> axum::http::HeaderMap {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            format!("Bearer {value}").parse().unwrap(),
        );
        headers
    }

    /// A valid token of an organiser: authenticated, but without the role of customers or of Catalogue.
    pub(crate) fn organiser_token() -> String {
        token(
            &["ORGANIZER"],
            Some("organiser-1"),
            Algorithm::RS256,
            Some("test-key"),
        )
    }

    pub(crate) async fn router_test_credentials() -> (JwtVerifier, String, String, String) {
        let verifier = verifier("http://127.0.0.1:1/".to_owned());
        *verifier.keys.write().await = Some(CachedKeys {
            fetched_at: Instant::now(),
            keys: HashMap::from([(
                "test-key".to_owned(),
                (MODULUS.to_owned(), "AQAB".to_owned()),
            )]),
        });
        let customer = token(
            &["CUSTOMER"],
            Some("customer-1"),
            Algorithm::RS256,
            Some("test-key"),
        );
        let provisioner = token(
            &["INVENTORY_PROVISIONER"],
            None,
            Algorithm::RS256,
            Some("test-key"),
        );
        let another_customer = token(
            &["CUSTOMER"],
            Some("customer-2"),
            Algorithm::RS256,
            Some("test-key"),
        );
        (verifier, customer, another_customer, provisioner)
    }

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

    #[test]
    fn creates_verifier_from_the_default_configuration() {
        JwtVerifier::new(&crate::config::KeycloakConfig::default()).unwrap();
    }

    #[test]
    fn extracts_only_non_empty_bearer_tokens() {
        use super::bearer_token;
        use axum::http::{HeaderMap, HeaderValue, header};

        assert_eq!(bearer_token(&HeaderMap::new()), None);
        for value in ["Basic token", "Bearer", "Bearer   ", "Bearer token extra"] {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
            if value == "Bearer token extra" {
                assert_eq!(bearer_token(&headers), Some("token extra"));
            } else {
                assert_eq!(bearer_token(&headers), None);
            }
        }
        let mut invalid = HeaderMap::new();
        invalid.insert(
            header::AUTHORIZATION,
            HeaderValue::from_bytes(b"\xff").unwrap(),
        );
        assert_eq!(bearer_token(&invalid), None);
    }

    #[tokio::test]
    async fn verifies_customer_tokens_and_reuses_jwks_cache() {
        let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
        let verifier = verifier(url);
        let jwt = token(
            &["CUSTOMER"],
            Some("customer-1"),
            Algorithm::RS256,
            Some("test-key"),
        );

        let first = verifier.verify(&jwt).await.unwrap();
        assert_eq!(first.sub.as_deref(), Some("customer-1"));
        let second = verifier.verify(&jwt).await.unwrap();
        assert_eq!(second.sub.as_deref(), Some("customer-1"));

        let customer = verifier.authenticate_customer(&bearer(&jwt)).await.unwrap();
        assert_eq!(customer, "customer-1");
        server.stop().await;
    }

    #[tokio::test]
    async fn rejects_invalid_algorithms_and_missing_key_ids_before_fetching_jwks() {
        let verifier = verifier("http://127.0.0.1:1/".to_owned());
        let wrong_algorithm = token(&[], Some("customer-1"), Algorithm::HS256, Some("test-key"));
        let missing_key_id = token(&[], Some("customer-1"), Algorithm::RS256, None);

        assert!(matches!(
            verifier.verify(&wrong_algorithm).await,
            Err(super::AuthError::InvalidToken)
        ));
        assert!(matches!(
            verifier.verify(&missing_key_id).await,
            Err(super::AuthError::InvalidToken)
        ));
        assert!(matches!(
            verifier
                .authenticate_customer(&axum::http::HeaderMap::new())
                .await,
            Err(super::AuthError::MissingToken)
        ));
    }

    #[tokio::test]
    async fn rejects_invalid_subjects_and_tokens_without_customer_role() {
        let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
        let verifier = verifier(url);

        let no_role = token(
            &["INVENTORY_PROVISIONER"],
            Some("customer-1"),
            Algorithm::RS256,
            Some("test-key"),
        );
        assert!(matches!(
            verifier.authenticate_customer(&bearer(&no_role)).await,
            Err(super::AuthError::Forbidden(_))
        ));

        let empty_subject = token(
            &["CUSTOMER"],
            Some("  "),
            Algorithm::RS256,
            Some("test-key"),
        );
        assert!(matches!(
            verifier
                .authenticate_customer(&bearer(&empty_subject))
                .await,
            Err(super::AuthError::InvalidToken)
        ));

        server.stop().await;
    }

    #[tokio::test]
    async fn rejects_invalid_issuer_audience_expiry_and_signature() {
        let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
        let verifier = verifier(url);

        let valid = token(
            &["CUSTOMER"],
            Some("customer-1"),
            Algorithm::RS256,
            Some("test-key"),
        );
        let mut claims: Value = json!({
            "iss": "https://issuer.example",
            "aud": "inventory-orders",
            "exp": 1,
            "sub": "customer-1",
            "realm_access": {"roles":["CUSTOMER"]}
        });
        let expired = encode(
            &Header {
                kid: Some("test-key".into()),
                ..Header::new(Algorithm::RS256)
            },
            &claims,
            &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            verifier.verify(&expired).await,
            Err(super::AuthError::InvalidToken)
        ));

        let now = jsonwebtoken::get_current_timestamp();
        claims["exp"] = json!(now + 3600);
        claims["iss"] = json!("https://wrong.example");

        let wrong_issuer = encode(
            &Header {
                kid: Some("test-key".into()),
                ..Header::new(Algorithm::RS256)
            },
            &claims,
            &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            verifier.verify(&wrong_issuer).await,
            Err(super::AuthError::InvalidToken)
        ));

        claims["iss"] = json!(ISSUER);
        claims["aud"] = json!("wrong-audience");
        let wrong_audience = encode(
            &Header {
                kid: Some("test-key".into()),
                ..Header::new(Algorithm::RS256)
            },
            &claims,
            &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            verifier.verify(&wrong_audience).await,
            Err(super::AuthError::InvalidToken)
        ));

        claims["aud"] = json!("inventory-orders");
        claims["nbf"] = json!(now + 600);

        let not_yet_valid = encode(
            &Header {
                kid: Some("test-key".into()),
                ..Header::new(Algorithm::RS256)
            },
            &claims,
            &EncodingKey::from_rsa_pem(PRIVATE_KEY).unwrap(),
        )
        .unwrap();

        assert!(matches!(
            verifier.verify(&not_yet_valid).await,
            Err(super::AuthError::InvalidToken)
        ));

        let tampered = format!("{}x", valid);
        assert!(matches!(
            verifier.verify(&tampered).await,
            Err(super::AuthError::InvalidToken)
        ));
        server.stop().await;
    }

    #[tokio::test]
    async fn handles_unavailable_or_invalid_jwks_and_nonmatching_keys() {
        for (body, status) in [
            (jwks(), StatusCode::INTERNAL_SERVER_ERROR),
            (json!({"not":"a jwks"}), StatusCode::OK),
            (
                json!({"keys":[{"kid":"test-key","kty":"RSA","n":"invalid","e":"invalid"}]}),
                StatusCode::OK,
            ),
            (
                json!({"keys":[{"kid":"wrong-type","kty":"EC","n":MODULUS,"e":"AQAB"}]}),
                StatusCode::OK,
            ),
        ] {
            let (url, server) = serve_jwks(body, status).await;
            let verifier = verifier(url);
            let jwt = token(
                &["CUSTOMER"],
                Some("customer-1"),
                Algorithm::RS256,
                Some("test-key"),
            );
            let result = verifier.verify(&jwt).await;
            assert!(result.is_err());
            server.stop().await;
        }

        let verifier = verifier("http://127.0.0.1:1/".to_owned());
        let jwt = token(
            &["CUSTOMER"],
            Some("customer-1"),
            Algorithm::RS256,
            Some("test-key"),
        );
        assert!(matches!(
            verifier.verify(&jwt).await,
            Err(super::AuthError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn expired_cache_refreshes_and_a_fresh_cache_rejects_unknown_key_ids() {
        let (url, server) = serve_jwks(jwks(), StatusCode::OK).await;
        let verifier = verifier(url);
        *verifier.keys.write().await = Some(CachedKeys {
            fetched_at: Instant::now() - Duration::from_secs(61),
            keys: HashMap::new(),
        });
        let jwt = token(
            &["CUSTOMER"],
            Some("customer-1"),
            Algorithm::RS256,
            Some("test-key"),
        );
        assert!(verifier.verify(&jwt).await.is_ok());

        assert!(matches!(
            verifier.decoding_key("unknown").await,
            Err(super::AuthError::InvalidToken)
        ));
        server.stop().await;
    }

    #[tokio::test]
    async fn returns_invalid_token_for_unsupported_jwks_keys() {
        let (url, server) = serve_jwks(
            json!({"keys":[
                {"kid":"wrong-type","kty":"EC","alg":"RS256","use":"sig","n":MODULUS,"e":"AQAB"},
                {"kid":"wrong-alg","kty":"RSA","alg":"RS512","use":"sig","n":MODULUS,"e":"AQAB"},
                {"kid":"wrong-use","kty":"RSA","alg":"RS256","use":"enc","n":MODULUS,"e":"AQAB"}
            ]}),
            StatusCode::OK,
        )
        .await;
        let verifier = verifier(url);
        let jwt = token(
            &["CUSTOMER"],
            Some("customer-1"),
            Algorithm::RS256,
            Some("test-key"),
        );
        assert!(matches!(
            verifier.verify(&jwt).await,
            Err(super::AuthError::InvalidToken)
        ));
        server.stop().await;
    }

    #[tokio::test]
    async fn uses_fresh_cache_after_waiting_for_another_refresh() {
        let verifier = verifier("http://127.0.0.1:1/".to_owned());
        *verifier.keys.write().await = Some(CachedKeys {
            fetched_at: Instant::now() - Duration::from_secs(61),
            keys: HashMap::new(),
        });

        let refresh_guard = verifier.refresh_lock.lock().await;
        let task_verifier = verifier.clone();
        let (started, waiting) = oneshot::channel();
        let task = tokio::spawn(async move {
            let _ = started.send(());
            task_verifier.decoding_key("test-key").await
        });
        waiting.await.unwrap();

        *verifier.keys.write().await = Some(CachedKeys {
            fetched_at: Instant::now(),
            keys: HashMap::from([(
                "test-key".to_owned(),
                (MODULUS.to_owned(), "AQAB".to_owned()),
            )]),
        });
        drop(refresh_guard);

        assert!(task.await.unwrap().is_ok());
    }

    #[test]
    fn unavailable_authentication_error_maps_to_service_unavailable() {
        assert_eq!(
            super::AuthError::Unavailable.into_response().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
    }
}
