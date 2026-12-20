//! Shared HTTP header handling for holds and orders (L11).

use crate::domain::RequestKey;
use crate::error::{self, Problem, Result};
use axum::http::HeaderMap;

/// The ETag of a representation: its version (L11).
pub(crate) fn etag(version: u32) -> String {
    format!("\"{version}\"")
}

/// Parses the `Idempotency-Key` header into a key: a UUID, compared in lower case.
pub(crate) fn idempotency_key(headers: &HeaderMap) -> Result<RequestKey> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .and_then(RequestKey::parse)
        .ok_or(Problem::new(
            &error::INVALID_IDEMPOTENCY_KEY,
            "Idempotency-Key must be a UUID",
        ))
}
