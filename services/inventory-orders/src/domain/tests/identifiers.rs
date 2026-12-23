//! Public identifiers and idempotency key normalization (L11, L16).

use crate::domain::{CancellationId, CustomerId, HoldId, OrderId, RequestKey, SeatId, SessionId};
use serde_json::json;

#[test]
fn numbered_identifiers_parse_and_print_their_public_form() {
    assert_eq!(HoldId::parse("hold_42"), Some(HoldId::new(42).unwrap()));
    assert_eq!(HoldId::new(42).unwrap().to_string(), "hold_42");
    assert_eq!(OrderId::parse("ord_3").map(OrderId::number), Some(3));
    for invalid in ["42", "ord_42", "hold_", "hold_x", "HOLD_1"] {
        assert_eq!(HoldId::parse(invalid), None, "{invalid}");
    }
    assert!(serde_json::from_value::<HoldId>(json!("ord_1")).is_err());
}

#[test]
fn cancellation_identifiers_preserve_their_public_form() {
    let id = CancellationId::new(42).unwrap();

    assert_eq!(id.number(), 42);
    assert_eq!(id.to_string(), "can_42");
    assert_eq!(CancellationId::parse("can_42"), Some(id));

    assert_eq!(serde_json::to_value(id).unwrap(), json!("can_42"));
    assert_eq!(
        serde_json::from_value::<CancellationId>(json!("can_42")).unwrap(),
        id
    );
}

#[test]
fn invalid_cancellation_identifiers_are_rejected() {
    assert!(CancellationId::new(0).is_none());
    assert!(CancellationId::new(-1).is_none());

    for invalid in [
        "", "42", "can_", "can_0", "can_01", "can_-1", "can_x", "CAN_1", "ord_1", "hold_1",
    ] {
        assert_eq!(CancellationId::parse(invalid), None, "{invalid}");

        assert!(serde_json::from_value::<CancellationId>(json!(invalid)).is_err());
    }
}

#[test]
fn a_request_key_is_a_uuid_kept_in_lower_case() {
    let key = RequestKey::parse("11111111-AAAA-4111-8111-111111111111").unwrap();
    assert_eq!(key.to_string(), "11111111-aaaa-4111-8111-111111111111");
    for invalid in [
        "",
        "not-a-uuid",
        "11111111-1111-4111-8111-11111111111g",
        "111111111111-4111-8111-111111111111",
    ] {
        assert_eq!(RequestKey::parse(invalid), None, "{invalid}");
    }
}

// -----------------------------------------------------------------------------
// Smart constructors and deserialization (L16)
// -----------------------------------------------------------------------------

#[test]
fn empty_identifiers_are_rejected_at_construction() {
    assert!(SeatId::new("").is_none());
    assert!(CustomerId::new("").is_none());
    assert!(SessionId::new("").is_none());
}

#[test]
fn serde_cannot_bypass_identifier_validation() {
    assert!(serde_json::from_value::<SeatId>(json!("")).is_err());
    assert!(serde_json::from_value::<SessionId>(json!("")).is_err());
    assert!(serde_json::from_value::<CustomerId>(json!("")).is_err());
    assert!(serde_json::from_value::<OrderId>(json!("ord_01")).is_err());
    assert!(serde_json::from_value::<HoldId>(json!("hold_-1")).is_err());
}

#[test]
fn opaque_identifiers_keep_their_original_representation() {
    let seat: SeatId = serde_json::from_value(json!("A-01")).unwrap();
    assert_eq!(seat.as_str(), "A-01");
    assert_eq!(serde_json::to_value(seat).unwrap(), json!("A-01"));
}

#[test]
fn generated_identifiers_require_positive_numbers() {
    assert!(HoldId::new(0).is_none());
    assert!(OrderId::new(-1).is_none());
    assert!(OrderId::new(i64::MAX).is_some());
}

#[test]
fn public_identifiers_reject_aliases_and_overflow() {
    for value in [
        "hold_+1",
        "hold_01",
        "hold_0",
        "hold_-1",
        "hold_9223372036854775808",
    ] {
        assert_eq!(HoldId::parse(value), None, "{value}");
    }
    for value in [
        "ord_+1",
        "ord_01",
        "ord_0",
        "ord_-1",
        "ord_9223372036854775808",
    ] {
        assert_eq!(OrderId::parse(value), None, "{value}");
    }
}
