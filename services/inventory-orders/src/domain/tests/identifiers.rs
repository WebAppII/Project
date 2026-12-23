//! Public identifiers and idempotency key normalization (L11, L16).

use crate::domain::{CancellationId, CustomerId, HoldId, OrderId, RequestKey, SeatId, SessionId};
use serde_json::json;

#[test]
fn numbered_identifiers_parse_and_print_their_public_form() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual = HoldId::parse("hold_42");

    // Assert
    assert_eq!(actual, Some(HoldId::new(42).unwrap()));

    // Act
    let actual = HoldId::new(42).unwrap().to_string();

    // Assert
    assert_eq!(actual, "hold_42");

    // Act
    let actual = OrderId::parse("ord_3").map(OrderId::number);

    // Assert
    assert_eq!(actual, Some(3));
    for invalid in ["42", "ord_42", "hold_", "hold_x", "HOLD_1"] {
        // Act
        let actual = HoldId::parse(invalid);

        // Assert
        assert_eq!(actual, None, "{invalid}");
    }

    // Act
    let actual = serde_json::from_value::<HoldId>(json!("ord_1"));

    // Assert
    assert!(actual.is_err());
}

#[test]
fn cancellation_identifiers_preserve_their_public_form() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let id = CancellationId::new(42).unwrap();

    // Assert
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
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual = CancellationId::new(0);

    // Assert
    assert!(actual.is_none());

    // Act
    let actual = CancellationId::new(-1);

    // Assert
    assert!(actual.is_none());

    for invalid in [
        "", "42", "can_", "can_0", "can_01", "can_-1", "can_x", "CAN_1", "ord_1", "hold_1",
    ] {
        // Act
        let actual = CancellationId::parse(invalid);

        // Assert
        assert_eq!(actual, None, "{invalid}");

        // Act
        let actual = serde_json::from_value::<CancellationId>(json!(invalid));

        // Assert
        assert!(actual.is_err());
    }
}

#[test]
fn a_request_key_is_a_uuid_kept_in_lower_case() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let key = RequestKey::parse("11111111-AAAA-4111-8111-111111111111").unwrap();

    // Assert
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
    // Arrange (inline inputs or shared fixtures)

    // Act
    let seat = SeatId::new("");
    let customer = CustomerId::new("");
    let session = SessionId::new("");

    // Assert
    assert!(seat.is_none());
    assert!(customer.is_none());
    assert!(session.is_none());
}

#[test]
fn serde_cannot_bypass_identifier_validation() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let seat = serde_json::from_value::<SeatId>(json!(""));
    let session = serde_json::from_value::<SessionId>(json!(""));
    let customer = serde_json::from_value::<CustomerId>(json!(""));
    let order = serde_json::from_value::<OrderId>(json!("ord_01"));
    let hold = serde_json::from_value::<HoldId>(json!("hold_-1"));

    // Assert
    assert!(seat.is_err());
    assert!(session.is_err());
    assert!(customer.is_err());
    assert!(order.is_err());
    assert!(hold.is_err());
}

#[test]
fn opaque_identifiers_keep_their_original_representation() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let seat: SeatId = serde_json::from_value(json!("A-01")).unwrap();

    // Assert
    assert_eq!(seat.as_str(), "A-01");
    assert_eq!(serde_json::to_value(seat).unwrap(), json!("A-01"));
}

#[test]
fn generated_identifiers_require_positive_numbers() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let zero_hold = HoldId::new(0);
    let negative_order = OrderId::new(-1);
    let largest_order = OrderId::new(i64::MAX);

    // Assert
    assert!(zero_hold.is_none());
    assert!(negative_order.is_none());
    assert!(largest_order.is_some());
}

#[test]
fn public_identifiers_reject_aliases_and_overflow() {
    // Arrange (inline inputs or shared fixtures)

    for value in [
        "hold_+1",
        "hold_01",
        "hold_0",
        "hold_-1",
        "hold_9223372036854775808",
    ] {
        // Act
        let actual = HoldId::parse(value);

        // Assert
        assert_eq!(actual, None, "{value}");
    }
    for value in [
        "ord_+1",
        "ord_01",
        "ord_0",
        "ord_-1",
        "ord_9223372036854775808",
    ] {
        // Act
        let actual = OrderId::parse(value);

        // Assert
        assert_eq!(actual, None, "{value}");
    }
}
