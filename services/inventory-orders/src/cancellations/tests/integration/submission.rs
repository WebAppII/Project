//! Exercise the real submission handler with a controlled Ticketing adapter.

use super::db::create_order;
use crate::cancellations::ports::{TicketCheck, Ticketing, TicketingGate};
use crate::domain::{OrderId, RequestKey};
use crate::service::ServiceError;
use crate::test_support::{ORDER_KEY, database, json_of};
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    response::Response,
};
use sqlx::PgPool;
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tower::ServiceExt;

#[derive(Clone, Copy)]
enum Outcome {
    Clear,
    Used,
    Timeout,
    Unavailable,
    WrongOrder,
}

struct Stub {
    result: Outcome,
    calls: Arc<AtomicUsize>,
}

impl Ticketing for Stub {
    fn check<'a>(
        &'a self,
        order: OrderId,
        caller: &'a str,
        key: &'a RequestKey,
        correlation_id: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<TicketCheck, ServiceError>> + Send + 'a>,
    > {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(caller, "customer-1");
            assert_eq!(key.to_string(), ORDER_KEY);
            assert_eq!(correlation_id, "cancel-1");
            match self.result {
                Outcome::Timeout => std::future::pending().await,
                Outcome::Unavailable => Err(ServiceError::TicketingUnavailable),
                outcome => Ok(TicketCheck {
                    order_id: if matches!(outcome, Outcome::WrongOrder) {
                        OrderId::new(order.number() + 1).unwrap()
                    } else {
                        order
                    },
                    already_used: matches!(outcome, Outcome::Used),
                }),
            }
        })
    }
}

async fn fixture(db: &PgPool, outcome: Option<Outcome>) -> (Router, String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let gate = outcome.map(|result| TicketingGate {
        adapter: Arc::new(Stub {
            result,
            calls: calls.clone(),
        }),
        timeout: Duration::from_millis(100),
    });
    let (verifier, customer, _, _) = crate::auth::tests::router_test_credentials().await;
    let app = crate::state::App {
        db: db.clone(),
        verifier,
    };
    let router = crate::router::router_with_ticketing(
        app,
        Duration::from_secs(30),
        &crate::config::CorsConfig::default(),
        gate,
    );
    (router, customer, calls)
}

async fn submit(app: &Router, token: &str, id: OrderId, tag: &str) -> Response {
    let req = Request::post(format!("/orders/{id}/cancellation"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::IF_MATCH, tag)
        .header(header::CONTENT_TYPE, "application/json")
        .header("idempotency-key", ORDER_KEY)
        .header("x-request-id", "cancel-1")
        .body(Body::from(r#"{"reason":"Unavailable"}"#))
        .unwrap();
    app.clone().oneshot(req).await.unwrap()
}

#[tokio::test]
async fn submission_is_disabled_without_ticketing() {
    // Arrange
    let db = crate::test_support::unreachable_database();
    let (app, token, _) = fixture(&db, None).await;

    // Act
    let actual = submit(&app, &token, OrderId::new(1).unwrap(), r#""1""#)
        .await
        .status();

    // Assert
    assert_eq!(actual, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn submission_returns_the_original_response_without_rechecking_tickets() {
    // Arrange
    let (_container, db) = database().await;
    let id = create_order(&db).await;
    let (app, token, calls) = fixture(&db, Some(Outcome::Clear)).await;

    // Act
    let stale = submit(&app, &token, id, r#""2""#).await;

    // Assert
    assert_eq!(stale.status(), StatusCode::PRECONDITION_FAILED);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let response = submit(&app, &token, id, r#""1""#).await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(
        response.headers()[header::LOCATION],
        format!("/orders/{id}/cancellation")
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let original = json_of(response).await;
    assert_eq!(original["state"], "REQUESTED");
    assert_eq!(original["seatsReleased"], false);
    let replay = submit(&app, &token, id, r#""1""#).await;
    assert_eq!(replay.status(), StatusCode::ACCEPTED);
    assert_eq!(json_of(replay).await, original);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
#[ignore = "requires Docker"]
async fn unverified_or_used_tickets_leave_the_order_unchanged() {
    // Arrange
    let (_container, db) = database().await;
    let id = create_order(&db).await;

    for (outcome, expected) in [
        (Outcome::Used, StatusCode::CONFLICT),
        (Outcome::Timeout, StatusCode::SERVICE_UNAVAILABLE),
        (Outcome::Unavailable, StatusCode::SERVICE_UNAVAILABLE),
        (Outcome::WrongOrder, StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let (app, token, calls) = fixture(&db, Some(outcome)).await;

        // Act
        let actual = submit(&app, &token, id, r#""1""#).await.status();

        // Assert
        assert_eq!(actual, expected);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let unchanged: bool = sqlx::query_scalar(
            "SELECT response->>'state'='PENDING_PAYMENT' AND response->>'version'='1'
             AND NOT EXISTS(SELECT 1 FROM order_cancellations WHERE order_id=$1)
             AND NOT EXISTS(SELECT 1 FROM cancellation_idempotency)
             FROM orders WHERE id=$1",
        )
        .bind(id.number())
        .fetch_one(&db)
        .await
        .unwrap();
        assert!(unchanged);
    }
}
