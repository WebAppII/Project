//! Cancellation request binding and validation (L12, L16, L21).

use crate::cancellations::dto::RawCancellationRequest;
use crate::cancellations::validation::CancellationRequest;
use serde_json::json;

// -----------------------------------------------------------------------------
// Request validation
// -----------------------------------------------------------------------------

#[test]
fn a_valid_cancellation_reason_is_preserved() {
    // Arrange
    let raw = RawCancellationRequest {
        reason: "I can no longer attend.".to_owned(),
    };

    // Act
    let request = CancellationRequest::try_from(raw).unwrap();

    // Assert
    assert_eq!(request.reason, "I can no longer attend.");
}

#[test]
fn a_single_character_reason_is_accepted() {
    // Arrange
    let raw = RawCancellationRequest {
        reason: "A".to_owned(),
    };

    // Act
    let request = CancellationRequest::try_from(raw).unwrap();

    // Assert
    assert_eq!(request.reason, "A");
}

#[test]
fn an_empty_reason_reports_a_field_violation() {
    // Arrange
    let raw = RawCancellationRequest {
        reason: String::new(),
    };

    // Act
    let errors = CancellationRequest::try_from(raw).unwrap_err();

    // Assert
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].field, "reason");
    assert_eq!(errors[0].code, "required");
}

// -----------------------------------------------------------------------------
// JSON binding
// -----------------------------------------------------------------------------

#[test]
fn a_missing_reason_is_rejected_during_binding() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let result = serde_json::from_value::<RawCancellationRequest>(json!({}));

    // Assert
    assert!(result.is_err());
}

#[test]
fn a_non_string_reason_is_rejected_during_binding() {
    // Arrange (inline inputs or shared fixtures)

    for value in [json!(123), json!(true), json!(null), json!([])] {
        // Act
        let result = serde_json::from_value::<RawCancellationRequest>(json!({"reason": value}));

        // Assert
        assert!(result.is_err());
    }
}

#[test]
fn unknown_cancellation_fields_are_rejected() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let result = serde_json::from_value::<RawCancellationRequest>(json!({
        "reason": "I can no longer attend.",
        "state": "COMPLETED"
    }));

    // Assert
    assert!(result.is_err());
}
