//! Tests for structured logging, request correlation and sensitive data (L25).
//!
//! Each test captures logs in memory without changing the global subscriber (L21).

use super::{LogFormat, levels, subscriber};
use crate::test_support::LogBuffer;

// -----------------------------------------------------------------------------
// Log capture
// -----------------------------------------------------------------------------

fn parse_event(output: &str) -> serde_json::Value {
    assert!(!output.trim().is_empty(), "Expected a log event");

    serde_json::from_str(output).expect("Expected one valid JSON log event")
}

fn capture(format: LogFormat, spec: &str, action: impl FnOnce()) -> String {
    let output = LogBuffer::default();
    let writer = output.clone();

    let logger = subscriber(format, levels(spec).unwrap(), move || writer.clone());

    tracing::subscriber::with_default(logger, action);

    output.contents()
}

mod integration;
mod unit;
