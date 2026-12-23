//! Cancellation request binding and validation (L12, L16, L21).

use crate::cancellations::dto::RawCancellationRequest;
use crate::cancellations::validation::CancellationRequest;
use serde_json::json;

// -----------------------------------------------------------------------------
// Request validation
// -----------------------------------------------------------------------------

#[test]
fn a_valid_cancellation_reason_is_preserved() {
    let raw = RawCancellationRequest {
        reason: "I can no longer attend.".to_owned(),
    };

    let request = CancellationRequest::try_from(raw).unwrap();

    assert_eq!(request.reason, "I can no longer attend.");
}

#[test]
fn a_single_character_reason_is_accepted() {
    let raw = RawCancellationRequest {
        reason: "A".to_owned(),
    };

    let request = CancellationRequest::try_from(raw).unwrap();

    assert_eq!(request.reason, "A");
}

#[test]
fn an_empty_reason_reports_a_field_violation() {
    let raw = RawCancellationRequest {
        reason: String::new(),
    };

    let errors = CancellationRequest::try_from(raw).unwrap_err();

    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].field, "reason");
    assert_eq!(errors[0].code, "required");
}

// -----------------------------------------------------------------------------
// JSON binding
// -----------------------------------------------------------------------------

#[test]
fn a_missing_reason_is_rejected_during_binding() {
    let result = serde_json::from_value::<RawCancellationRequest>(json!({}));

    assert!(result.is_err());
}

#[test]
fn a_non_string_reason_is_rejected_during_binding() {
    for value in [json!(123), json!(true), json!(null), json!([])] {
        let result = serde_json::from_value::<RawCancellationRequest>(json!({"reason": value}));

        assert!(result.is_err());
    }
}

#[test]
fn unknown_cancellation_fields_are_rejected() {
    let result = serde_json::from_value::<RawCancellationRequest>(json!({
        "reason": "I can no longer attend.",
        "state": "COMPLETED"
    }));

    assert!(result.is_err());
}
