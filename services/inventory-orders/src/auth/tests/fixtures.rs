//! Shared test tokens and local JWKS server (L23, L24).

use super::*;

pub(super) const PRIVATE_KEY: &[u8] = b"-----BEGIN PRIVATE KEY-----\n\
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
pub(super) const MODULUS: &str = "vnTm0PA34WG1BVlCQSsgUnBsHiPt6ka-gtCas-10uQ_q_N9bCxOvSjhC0b0U2s6eq-4ki-Ipm4lUIS-LjiJcxIBwKwnv5DCeZ3Tc7_A5B9xDh69mCXUXaMzYBS8mu4mwLZ1Z0CpP2gVKrtBnLEekcPmbYa7iSP5XbO2N-fJF79EUi_ZbvR4D1hXwE3wxbd8zHVPRIRUXqVm_iZGSalVt4RYjz7zCFjM9CsWrGesOYZPGorhTE_P-o6e4vn3UEZ7pHNqaojoVMwwfd3NqJW8O2fdE9OWl804qY8qYuV36iDtzC3D3HGIRmkKfT1Pc1Q1yKm7Fg5NBA8D2ThwITVURHw";
pub(super) const ISSUER: &str = "https://issuer.example";

pub(super) struct TestServer {
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl TestServer {
    pub(super) async fn stop(self) {
        self.shutdown
            .send(())
            .expect("JWKS server is still running");
        self.task
            .await
            .expect("JWKS server should shut down cleanly");
    }
}

pub(super) async fn serve_jwks(body: Value, status: StatusCode) -> (String, TestServer) {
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

pub(super) fn verifier(jwks_url: String) -> JwtVerifier {
    JwtVerifier::new(&crate::config::KeycloakConfig {
        issuer: ISSUER.to_owned(),
        jwks_url,
        ..Default::default()
    })
    .unwrap()
}

pub(in crate::auth) fn jwks() -> Value {
    json!({"keys": [
        {"kid":"test-key","kty":"RSA","alg":"RS256","use":"sig","n":MODULUS,"e":"AQAB"},
        {"kid":"no-alg","kty":"RSA","n":MODULUS,"e":"AQAB"},
        {"kid":"no-use","kty":"RSA","alg":"RS256","n":MODULUS,"e":"AQAB"},
        {"kid":"wrong-type","kty":"EC","alg":"RS256","use":"sig","n":MODULUS,"e":"AQAB"},
        {"kid":"wrong-alg","kty":"RSA","alg":"RS512","use":"sig","n":MODULUS,"e":"AQAB"},
        {"kid":"wrong-use","kty":"RSA","alg":"RS256","use":"enc","n":MODULUS,"e":"AQAB"}
    ]})
}

pub(super) fn token(
    roles: &[&str],
    subject: Option<&str>,
    algorithm: Algorithm,
    key_id: Option<&str>,
) -> String {
    token_with_client(roles, subject, algorithm, key_id, None)
}

/// Builds a signed test token with an optional authorised client (L23, L24).
fn token_with_client(
    roles: &[&str],
    subject: Option<&str>,
    algorithm: Algorithm,
    key_id: Option<&str>,
    client_id: Option<&str>,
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
            "azp": client_id,
            "realm_access": {"roles": roles}
        }),
        &signing_key,
    )
    .unwrap()
}

pub(super) fn bearer(value: &str) -> axum::http::HeaderMap {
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

pub(crate) fn admin_token() -> String {
    token(
        &["ADMIN"],
        Some("admin-1"),
        Algorithm::RS256,
        Some("test-key"),
    )
}

/// A signed service token for Ticketing order context requests (L23, L24).
pub(crate) fn ticketing_token() -> String {
    token_with_client(
        &["TICKET_CONTEXT_READER"],
        Some("ticketing-service-account-id"),
        Algorithm::RS256,
        Some("test-key"),
        Some("ticketing-service"),
    )
}
