//! Common HTTP error contract for Inventory & Orders (L13).
//!
//! Conversions classify failures. `IntoResponse` attaches a problem to the
//! response. The middleware adds the request context and renders RFC 9457
//! problem details (L12, L13, L25).

mod classes;
mod conversion;
mod middleware;

pub(crate) use classes::*;
pub(crate) use middleware::{
    enforce_timeout, method_not_allowed, panic_to_problem, render_problems, route_not_found,
};

use crate::service::FieldViolation;
use axum::response::{IntoResponse, Response};

/// Describes one failure, with an optional authentication challenge
/// and field violations for invalid input (L13, L16).
#[derive(Clone, Debug)]
pub(crate) struct Problem {
    class: &'static ProblemClass,
    detail: &'static str,
    challenge: Option<&'static str>,
    errors: Vec<FieldViolation>,
}

impl Problem {
    pub(crate) const fn new(class: &'static ProblemClass, detail: &'static str) -> Self {
        Self {
            class,
            detail,
            challenge: None,
            errors: Vec::new(),
        }
    }

    /// Sets the `WWW-Authenticate` value sent with this problem.
    pub(crate) fn with_challenge(mut self, challenge: &'static str) -> Self {
        self.challenge = Some(challenge);
        self
    }

    /// Lists the fields that broke a rule; they are rendered sorted by field.
    pub(crate) fn with_errors(mut self, mut errors: Vec<FieldViolation>) -> Self {
        errors.sort_by(|a, b| a.field.cmp(&b.field));
        self.errors = errors;
        self
    }
}

pub(crate) type Result<T> = std::result::Result<T, Problem>;

impl IntoResponse for Problem {
    /// Attaches the problem to the response so [`render_problems`] can add the request path as `instance`.
    fn into_response(self) -> Response {
        let mut response = self.class.status.into_response();
        response.extensions_mut().insert(self);
        response
    }
}

#[cfg(test)]
mod tests;
