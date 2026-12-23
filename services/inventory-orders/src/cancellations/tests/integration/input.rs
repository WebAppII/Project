//! Exercise the HTTP boundary without exposing a production POST route (L21, L24).

use crate::auth::{self, VerifiedAdmin};
use crate::cancellations::{
    http::cancellation_input, service::CancellationCaller, validation::CancellationRequest,
};
use crate::domain::ReadScope;
use crate::error::{self, Problem};
use crate::http::extract::ValidatedJson;
use crate::request_id::{self, RequestContext};
use crate::test_support::ORDER_KEY;
use axum::{
    Extension, Router,
    body::Body,
    extract::Path,
    http::{HeaderMap, Request, StatusCode, header},
    middleware,
    routing::post,
};
use tower::ServiceExt;

// This test handler checks a fixed version and never accepts a cancellation.
async fn probe(
    Extension(scope): Extension<ReadScope>,
    admin: Option<Extension<VerifiedAdmin>>,
    Extension(context): Extension<RequestContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: error::Result<ValidatedJson<CancellationRequest>>,
) -> error::Result<String> {
    let (cmd, condition) =
        cancellation_input(scope, admin.map(|a| a.0), &id, &headers, context, body)?;
    if !condition.matches(3) {
        return Err(Problem::new(
            &error::PRECONDITION_FAILED,
            "Stale order ETag",
        ));
    }
    assert_eq!(cmd.correlation_id, "cancel-test");
    Ok(match cmd.caller {
        CancellationCaller::Customer(id) => id.as_str().to_owned(),
        CancellationCaller::Administrator(subject) => subject,
    })
}

async fn fixture() -> (Router, String) {
    let (verifier, customer, _, _) = auth::tests::router_test_credentials().await;
    let app = Router::new()
        .route("/orders/{id}/cancellation", post(probe))
        .route_layer(middleware::from_fn_with_state(
            verifier,
            auth::require_customer_or_admin,
        ))
        .layer(middleware::from_fn(error::render_problems));
    (request_id::with_correlation(app), customer)
}

async fn send(app: &Router, token: &str, tags: &[&str]) -> axum::response::Response {
    let mut req = Request::post("/orders/ord_7/cancellation")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .header("idempotency-key", ORDER_KEY)
        .header("x-request-id", "cancel-test");
    for tag in tags {
        req = req.header(header::IF_MATCH, *tag);
    }
    app.clone()
        .oneshot(req.body(Body::from(r#"{"reason":"Unavailable"}"#)).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn cancellation_requires_an_if_match_header() {
    // Arrange
    let (app, customer) = fixture().await;

    // Act
    let actual = send(&app, &customer, &[]).await.status();

    // Assert
    assert_eq!(actual, StatusCode::PRECONDITION_REQUIRED);
}

#[tokio::test]
async fn cancellation_requires_one_matching_strong_order_tag() {
    // Arrange
    let (app, customer) = fixture().await;

    for tags in [
        vec!["*"],
        vec![r#""2""#],
        vec![r#"W/"3""#],
        vec![r#""3""#, r#""2""#],
        vec![r#""2", "3""#],
    ] {
        // Act
        let actual = send(&app, &customer, &tags).await.status();

        // Assert
        assert_eq!(actual, StatusCode::PRECONDITION_FAILED);
    }
}

#[tokio::test]
async fn cancellation_keeps_the_verified_caller_identity() {
    // Arrange
    let (app, customer) = fixture().await;

    for (token, expected) in [
        (customer, "customer-1"),
        (auth::tests::admin_token(), "admin-1"),
    ] {
        // Act
        let response = send(&app, &token, &[r#""3""#]).await;

        // Assert
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 128)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), expected.as_bytes());
    }
}
