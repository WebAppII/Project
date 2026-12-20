//! Conditional reads without a database or network listener (L11, L21).
use super::{conditional_json, matches_version};
use axum::http::{HeaderMap, StatusCode, header};

#[test]
fn weak_comparison_accepts_lists_repeated_headers_and_wildcards() {
    for value in ["*", r#"W/"1""#, r#""a,b", W/"1""#, r#""1", "3""#] {
        let mut headers = HeaderMap::new();
        headers.append(header::IF_NONE_MATCH, "\"9\"".parse().unwrap());
        headers.append(header::IF_NONE_MATCH, value.parse().unwrap());
        assert!(matches_version(&headers, "\"1\""));
        assert_eq!(
            conditional_json(&headers, 1, "data").status(),
            StatusCode::NOT_MODIFIED
        );
    }
}

#[test]
fn missing_or_stale_tags_return_the_current_representation() {
    let mut headers = HeaderMap::new();
    assert_eq!(
        conditional_json(&headers, 2, "data").status(),
        StatusCode::OK
    );
    headers.insert(header::IF_NONE_MATCH, "\"1\"".parse().unwrap());
    let response = conditional_json(&headers, 2, "data");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::ETAG], "\"2\"");
}
