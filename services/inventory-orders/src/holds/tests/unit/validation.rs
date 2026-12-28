//! Seat selection validation without HTTP or database access (L16, L21).

use crate::holds::{dto::RawHoldRequest, validation::HoldRequest};

#[test]
fn an_empty_seat_id_is_reported_at_its_original_index() {
    // Arrange
    let input = RawHoldRequest {
        seat_ids: vec!["seat-01".into(), String::new()],
    };

    // Act
    let Err(errors) = HoldRequest::try_from(input) else {
        panic!("an empty seat ID must be rejected");
    };

    // Assert
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].field, "seatIds[1]");
    assert_eq!(errors[0].code, "invalid_value");
}

#[test]
fn collection_and_item_errors_are_reported_together() {
    // Arrange
    let mut ids: Vec<_> = (1..=9).map(|i| format!("seat-{i}")).collect();
    ids.extend([String::new(), "seat-1".into()]);
    let input = RawHoldRequest { seat_ids: ids };

    let Err(errors) = HoldRequest::try_from(input) else {
        panic!("expected collection and item violations");
    };

    // Act
    let fields: Vec<_> = errors.iter().map(|error| error.field.as_str()).collect();

    // Assert
    assert_eq!(fields, ["seatIds", "seatIds[9]", "seatIds[10]"]);
}
