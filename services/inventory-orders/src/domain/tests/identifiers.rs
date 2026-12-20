//! Public identifiers and idempotency key normalization (L11, L16).

use crate::domain::{HoldId, OrderId, RequestKey};
use serde_json::json;

#[test]
fn numbered_identifiers_parse_and_print_their_public_form() {
    assert_eq!(HoldId::parse("hold_42"), Some(HoldId::new(42)));
    assert_eq!(HoldId::new(42).to_string(), "hold_42");
    assert_eq!(OrderId::parse("ord_3").map(OrderId::number), Some(3));
    for invalid in ["42", "ord_42", "hold_", "hold_x", "HOLD_1"] {
        assert_eq!(HoldId::parse(invalid), None, "{invalid}");
    }
    assert!(serde_json::from_value::<HoldId>(json!("ord_1")).is_err());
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
