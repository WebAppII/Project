//! Exercises the Axum router in memory with test bearer tokens (L21, L23, L24).

use crate::router::router;
use crate::state::App;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, Response},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration as StdDuration;
use tower::ServiceExt;

pub(crate) const HOLD_KEY: &str = "11111111-1111-4111-8111-111111111111";
pub(crate) const ORDER_KEY: &str = "22222222-2222-4222-8222-222222222222";

/// The router over `db`, with the bearer tokens of a customer, of another customer and of Catalogue.
pub(crate) struct Client {
    pub(crate) app: Router,
    pub(crate) customer: String,
    pub(crate) other_customer: String,
    pub(crate) provisioner: String,
}

pub(crate) async fn client(db: PgPool) -> Client {
    client_with_leases(db, None).await
}

pub(crate) async fn client_with_leases(
    db: PgPool,
    leases: Option<crate::holds::leases::Leases>,
) -> Client {
    let (verifier, customer, other_customer, provisioner) =
        crate::auth::tests::router_test_credentials().await;
    Client {
        // Allow for slow containers. Dedicated middleware tests cover request timeouts.
        app: router(
            App {
                db,
                verifier,
                leases,
            },
            StdDuration::from_secs(30),
            &crate::config::CorsConfig::default(),
        ),
        customer,
        other_customer,
        provisioner,
    }
}

impl Client {
    pub(crate) async fn send(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        idempotency_key: Option<&str>,
        payload: Option<Value>,
    ) -> Response<Body> {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header("authorization", format!("Bearer {token}"));
        }
        if let Some(key) = idempotency_key {
            builder = builder.header("idempotency-key", key);
        }
        let body = match payload {
            Some(payload) => {
                builder = builder.header("content-type", "application/json");
                Body::from(payload.to_string())
            }
            None => Body::empty(),
        };
        self.app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap()
    }

    pub(crate) async fn provision(&self, session: &str, configuration: Value) -> Response<Body> {
        let uri = format!("/internal/sessions/{session}/inventory");
        self.send(
            "PUT",
            &uri,
            Some(&self.provisioner),
            None,
            Some(configuration),
        )
        .await
    }

    pub(crate) async fn hold(&self, session: &str, seat_id: &str) -> Response<Body> {
        let uri = format!("/sessions/{session}/holds");
        let payload = json!({"seatIds": [seat_id]});
        self.send(
            "POST",
            &uri,
            Some(&self.customer),
            Some(HOLD_KEY),
            Some(payload),
        )
        .await
    }

    pub(crate) async fn get(&self, uri: &str, token: Option<&str>) -> Response<Body> {
        self.send("GET", uri, token, None, None).await
    }
}

pub(crate) async fn json_of(response: Response<Body>) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap()
}
