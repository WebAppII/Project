//! Exercise the HTTP contract in memory with Tower's oneshot (L21).
//! The request header, handler context and response must share one ID.

use super::{HEADER, RequestContext, with_correlation};
use axum::{
    Extension, Router,
    body::{Body, to_bytes},
    extract::Request,
    http::StatusCode,
    middleware,
    routing::get,
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Barrier, time::timeout};
use tower::ServiceExt;

// -----------------------------------------------------------------------------
// HTTP fixtures
// -----------------------------------------------------------------------------

async fn echo(Extension(ctx): Extension<RequestContext>, req: Request) -> String {
    assert_eq!(req.headers().get_all(&HEADER).iter().count(), 1);
    assert_eq!(req.headers()[&HEADER], ctx.request_id.as_str());
    ctx.request_id
}

fn app() -> Router {
    let router = Router::new()
        .route("/", get(echo))
        .fallback(crate::error::route_not_found)
        .layer(middleware::from_fn(crate::error::render_problems));

    with_correlation(router)
}

fn request(id: &str) -> Request {
    Request::builder()
        .header(&HEADER, id)
        .body(Body::empty())
        .unwrap()
}

async fn response_id(router: Router, req: Request) -> String {
    let res = router.oneshot(req).await.unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get_all(&HEADER).iter().count(), 1);

    let id = res.headers()[&HEADER].to_str().unwrap().to_owned();
    let body = to_bytes(res.into_body(), 128).await.unwrap();

    assert_eq!(body.as_ref(), id.as_bytes());

    id
}

fn assert_generated(id: &str) {
    assert!((1..=128).contains(&id.len()));
    assert!(
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    );
}

// -----------------------------------------------------------------------------
// Valid IDs
// -----------------------------------------------------------------------------

#[tokio::test]
async fn valid_request_id_is_preserved() {
    // Arrange
    let req = request("client-1_A.2");

    // Act
    let id = response_id(app(), req).await;

    // Assert
    assert_eq!(id, "client-1_A.2");
}

#[tokio::test]
async fn maximum_length_request_id_is_accepted() {
    // Arrange
    let limit = "a".repeat(128);

    // Act
    let id = response_id(app(), request(&limit)).await;

    // Assert
    assert_eq!(id, limit);
}

// -----------------------------------------------------------------------------
// Missing, invalid and duplicate IDs
// -----------------------------------------------------------------------------

#[tokio::test]
async fn missing_request_id_is_generated() {
    // Arrange
    let req = Request::new(Body::empty());

    // Act
    let id = response_id(app(), req).await;

    // Assert
    assert_generated(&id);
}

#[tokio::test]
async fn blank_request_id_is_replaced() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let id = response_id(app(), request(" ")).await;

    // Assert
    assert_generated(&id);
}

#[tokio::test]
async fn invalid_request_id_is_replaced() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let id = response_id(app(), request("bad id")).await;

    // Assert
    assert_generated(&id);
}

#[tokio::test]
async fn oversized_request_id_is_replaced() {
    // Arrange
    let long = "a".repeat(129);

    // Act
    let id = response_id(app(), request(&long)).await;

    // Assert
    assert_generated(&id);
    assert_ne!(id, "a".repeat(128));
}

#[tokio::test]
async fn duplicate_request_ids_are_replaced() {
    // Arrange
    let req = Request::builder()
        .header(&HEADER, "first")
        .header(&HEADER, "second")
        .body(Body::empty())
        .unwrap();

    // Act
    let id = response_id(app(), req).await;

    // Assert
    assert_generated(&id);
    assert_ne!(id, "first");
    assert_ne!(id, "second");
}

// -----------------------------------------------------------------------------
// Concurrent request isolation
// -----------------------------------------------------------------------------

#[tokio::test]
async fn concurrent_requests_keep_their_own_ids() {
    // Arrange
    // Both handlers must enter before either can return (L22).
    let barrier = Arc::new(Barrier::new(2));

    let router = with_correlation(Router::new().route(
        "/",
        get(move |ctx: Extension<RequestContext>, req: Request| {
            let barrier = barrier.clone();

            async move {
                barrier.wait().await;
                echo(ctx, req).await
            }
        }),
    ));

    // Act
    let (a, b) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            response_id(router.clone(), request("first")),
            response_id(router, request("second"))
        )
    })
    .await
    .expect("both handlers should reach the barrier");

    // Assert
    assert_eq!(a, "first");
    assert_eq!(b, "second");
}

// -----------------------------------------------------------------------------
// Error responses and header propagation
// -----------------------------------------------------------------------------

#[tokio::test]
async fn problem_and_response_header_share_the_same_id() {
    // Arrange
    let req = Request::builder()
        .uri("/missing")
        .body(Body::empty())
        .unwrap();

    // Act
    let res = app().oneshot(req).await.unwrap();

    // Assert
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(res.headers().get_all(&HEADER).iter().count(), 1);

    let id = res.headers()[&HEADER].to_str().unwrap().to_owned();

    assert_generated(&id);

    let body = crate::test_support::json_of(res).await;

    assert_eq!(body["requestId"], id);
    assert_eq!(body["instance"], "/missing");
}

#[tokio::test]
async fn response_cannot_override_the_request_id() {
    // Arrange
    let router = Router::new().route("/", get(async || ([("x-request-id", "wrong")], "ok")));

    // Act
    let res = with_correlation(router)
        .oneshot(request("original"))
        .await
        .unwrap();

    // Assert
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers().get_all(&HEADER).iter().count(), 1);
    assert_eq!(res.headers()[&HEADER], "original");
}
