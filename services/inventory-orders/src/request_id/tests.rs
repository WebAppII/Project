//! Exercise the middleware without a network listener (L21, L22).
use super::{HEADER, RequestContext, correlate};
use axum::{
    Extension, Router, body::Body, extract::Request, http::StatusCode, middleware, routing::get,
};
use tower::ServiceExt;

async fn echo(Extension(ctx): Extension<RequestContext>, req: Request) -> String {
    assert_eq!(req.headers()[&HEADER], ctx.request_id.as_str());
    ctx.request_id
}

fn app() -> Router {
    Router::new()
        .route("/", get(echo))
        .fallback(crate::error::route_not_found)
        .layer(middleware::from_fn(crate::error::render_problems))
        .layer(middleware::from_fn(correlate))
}

async fn check(router: Router, ids: &[&str]) -> String {
    let mut builder = Request::builder().uri("/");
    for id in ids {
        builder = builder.header(&HEADER, *id);
    }
    let response = router
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let id = response.headers()[&HEADER].to_str().unwrap().to_owned();
    let body = axum::body::to_bytes(response.into_body(), 128)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), id.as_bytes());
    id
}

#[tokio::test]
async fn valid_ids_reach_the_handler_and_response() {
    let limit = "a".repeat(128);
    for id in ["client-1_A.2", limit.as_str()] {
        assert_eq!(check(app(), &[id]).await, id);
    }
}

#[tokio::test]
async fn missing_invalid_or_ambiguous_ids_are_replaced() {
    let long = "a".repeat(129);
    for ids in [
        vec![],
        vec![" "],
        vec!["bad id"],
        vec![long.as_str()],
        vec!["a", "b"],
    ] {
        let id = check(app(), &ids).await;
        assert!(!id.is_empty() && id.len() <= 128);
        assert!(!ids.contains(&id.as_str()));
    }
}

#[tokio::test]
async fn concurrent_requests_keep_their_own_ids() {
    let router = app();
    let a = tokio::spawn(check(router.clone(), &["first"]));
    let b = tokio::spawn(check(router, &["second"]));
    assert_eq!(a.await.unwrap(), "first");
    assert_eq!(b.await.unwrap(), "second");
}

#[tokio::test]
async fn problem_and_response_header_share_the_same_id() {
    let req = Request::builder()
        .uri("/missing")
        .body(Body::empty())
        .unwrap();
    let response = app().oneshot(req).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let id = response.headers()[&HEADER].to_str().unwrap().to_owned();
    let body = crate::test_support::json_of(response).await;
    assert_eq!(body["requestId"], id);
    assert_eq!(body["instance"], "/missing");
}
