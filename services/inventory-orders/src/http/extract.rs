//! Shared API version checks and JSON rejection mapping (L11, L13).

use crate::error::{self, Problem, Result};
use axum::{Json, extract::rejection::JsonRejection, http::HeaderMap};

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

/// Unwraps the parsed JSON body and maps extractor
/// rejections to the API's standard error format (L10, L13).
pub(crate) fn body<T>(payload: std::result::Result<Json<T>, JsonRejection>) -> Result<T> {
    match payload {
        Ok(Json(value)) => Ok(value),
        Err(rejection) => Err(Problem::from(rejection)),
    }
}
