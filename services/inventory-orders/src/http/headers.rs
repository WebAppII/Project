//! API versioning, idempotency and conditional requests (L11).

use crate::domain::RequestKey;
use crate::error::{self, Problem, Result};
use axum::{
    Json,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};

/// Checks the requested API version (L11, ADR-006).
/// Version `1.0` is the default when the header is omitted.
/// Unsupported versions return `400 Bad Request`.
pub(crate) fn version(headers: &HeaderMap) -> Result<()> {
    if headers
        .get("x-api-version")
        .is_some_and(|value| value != "1.0")
    {
        return Err(Problem::new(
            &error::UNSUPPORTED_API_VERSION,
            "Supported X-API-Version is 1.0",
        ));
    }
    Ok(())
}

/// Formats the representation version as a quoted entity tag (L11).
pub(crate) fn etag(version: u32) -> String {
    format!("\"{version}\"")
}

/// Parses and normalizes the UUID used to identify retries (L11).
pub(crate) fn idempotency_key(headers: &HeaderMap) -> Result<RequestKey> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .and_then(RequestKey::parse)
        .ok_or_else(|| {
            Problem::new(
                &error::INVALID_IDEMPOTENCY_KEY,
                "Idempotency-Key must be a UUID",
            )
        })
}

// -----------------------------------------------------------------------------
// Conditional reads (L11)
// -----------------------------------------------------------------------------

/// If-None-Match uses weak comparison. Commas inside quoted tags are data.
fn matches_version(headers: &HeaderMap, current: &str) -> bool {
    headers.get_all(header::IF_NONE_MATCH).iter().any(|value| {
        let mut quoted = false;
        value
            .as_bytes()
            .split(|byte| {
                if *byte == b'"' {
                    quoted = !quoted;
                }
                !quoted && *byte == b','
            })
            .any(|part| {
                let tag = part.trim_ascii();
                tag == b"*" || tag.strip_prefix(b"W/").unwrap_or(tag) == current.as_bytes()
            })
    })
}

/// Check the validator only after the caller's access has been established (L11, L24).
pub(crate) fn conditional_json<T: serde::Serialize>(
    headers: &HeaderMap,
    version: u32,
    value: T,
) -> Response {
    let current = etag(version);
    let unchanged = matches_version(headers, &current);
    let metadata = [
        (header::CACHE_CONTROL, "no-store".to_owned()),
        (header::ETAG, current),
    ];
    if unchanged {
        (StatusCode::NOT_MODIFIED, metadata).into_response()
    } else {
        (metadata, Json(value)).into_response()
    }
}

// -----------------------------------------------------------------------------
// Conditional writes (L11, L19)
// -----------------------------------------------------------------------------

/// If-Match requires strong comparison against the current ETag.
/// An omitted header allows an unconditional operation.
pub(crate) fn if_match(headers: &HeaderMap, version: u32) -> bool {
    if !headers.contains_key(header::IF_MATCH) {
        return true;
    }

    let current = etag(version);

    headers.get_all(header::IF_MATCH).iter().any(|value| {
        let mut quoted = false;

        value
            .as_bytes()
            .split(|byte| {
                if *byte == b'"' {
                    quoted = !quoted;
                }
                !quoted && *byte == b','
            })
            .any(|part| {
                let tag = part.trim_ascii();
                tag == b"*" || tag == current.as_bytes()
            })
    })
}

#[cfg(test)]
mod tests;
