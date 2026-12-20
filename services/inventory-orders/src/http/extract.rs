//! JSON extraction and validation errors (L10, L12, L13, L16).

use crate::error::{self, Problem, Result};
use crate::service::FieldViolation;
use axum::{
    Json,
    extract::{FromRequest, Request, rejection::JsonRejection},
};
use serde::de::DeserializeOwned;

/// Unwraps the parsed JSON body and maps extractor
/// rejections to the API's standard error format (L10, L13).
pub(crate) fn body<T>(payload: std::result::Result<Json<T>, JsonRejection>) -> Result<T> {
    match payload {
        Ok(Json(value)) => Ok(value),
        Err(rejection) => Err(Problem::from(rejection)),
    }
}

// -----------------------------------------------------------------------------
// Validated request bodies
// -----------------------------------------------------------------------------

/// Each feature converts its raw DTO into a checked input (L16).
pub(crate) trait JsonInput: TryFrom<Self::Raw, Error = Vec<FieldViolation>> {
    type Raw: DeserializeOwned;
    const DETAIL: &'static str;
}

/// Map JSON rejections to API problems and report field violations together (L13, L16).
pub(crate) struct ValidatedJson<T>(pub(crate) T);

impl<S: Send + Sync, T: JsonInput> FromRequest<S> for ValidatedJson<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let Json(raw) = Json::<T::Raw>::from_request(request, state)
            .await
            .map_err(Problem::from)?;

        T::try_from(raw).map(Self).map_err(|errors| {
            Problem::new(&error::VALIDATION_FAILED, T::DETAIL).with_errors(errors)
        })
    }
}
