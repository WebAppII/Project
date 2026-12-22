//! Conditional reads and writes without a database or network listener (L11, L21).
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

// -----------------------------------------------------------------------------
// Conditional writes (L11, L19)
// -----------------------------------------------------------------------------

#[test]
fn if_match_accepts_an_omitted_header() {
    let headers = HeaderMap::new();

    assert!(super::if_match(&headers, 1));
}

#[test]
fn if_match_accepts_matching_strong_tags_and_wildcards() {
    for value in ["*", "\"1\"", "\"2\", \"1\"", "\"a,b\", \"1\""] {
        let mut headers = HeaderMap::new();
        headers.insert(header::IF_MATCH, value.parse().unwrap());

        assert!(super::if_match(&headers, 1));
    }
}

#[test]
fn if_match_rejects_stale_and_weak_tags() {
    for value in ["\"2\"", "W/\"1\"", "\"3\", \"4\""] {
        let mut headers = HeaderMap::new();
        headers.insert(header::IF_MATCH, value.parse().unwrap());

        assert!(!super::if_match(&headers, 1));
    }
}

#[test]
fn if_match_accepts_repeated_headers_with_a_matching_tag() {
    let mut headers = HeaderMap::new();

    headers.append(header::IF_MATCH, "\"3\"".parse().unwrap());
    headers.append(header::IF_MATCH, "\"1\"".parse().unwrap());

    assert!(super::if_match(&headers, 1));
}
