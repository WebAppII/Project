//! Cancellation eligibility and initial state (L16, L21).

use crate::domain::{
    Cancellation, CancellationId, CancellationState, OrderId, within_cancellation_window,
};
use chrono::{DateTime, Duration, TimeZone, Utc};
use serde_json::json;

fn session_start() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 7, 10, 20, 0, 0)
        .single()
        .unwrap()
}

// -----------------------------------------------------------------------------
// Cancellation deadline
// -----------------------------------------------------------------------------

#[test]
fn cancellation_is_allowed_more_than_24_hours_before_the_session() {
    // Arrange
    let starts_at = session_start();

    // Act
    let requested_at = starts_at - Duration::hours(48);

    // Assert
    assert!(within_cancellation_window(starts_at, requested_at));
}

#[test]
fn cancellation_is_allowed_exactly_24_hours_before_the_session() {
    // Arrange
    let starts_at = session_start();

    // Act
    let requested_at = starts_at - Duration::hours(24);

    // Assert
    assert!(within_cancellation_window(starts_at, requested_at));
}

#[test]
fn cancellation_is_rejected_immediately_after_the_deadline() {
    // Arrange
    let starts_at = session_start();

    // Act
    let requested_at = starts_at - Duration::hours(24) + Duration::milliseconds(1);

    // Assert
    assert!(!within_cancellation_window(starts_at, requested_at));
}

#[test]
fn cancellation_is_rejected_when_the_session_has_started() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let starts_at = session_start();

    // Assert
    assert!(!within_cancellation_window(starts_at, starts_at));

    assert!(!within_cancellation_window(
        starts_at,
        starts_at + Duration::hours(1),
    ));
}

// -----------------------------------------------------------------------------
// Initial cancellation state
// -----------------------------------------------------------------------------

#[test]
fn an_accepted_cancellation_keeps_the_seats_reserved() {
    // Arrange
    let now = session_start() - Duration::hours(48);

    // Act
    let cancellation = Cancellation::requested(
        CancellationId::new(1).unwrap(),
        OrderId::new(7).unwrap(),
        "I can no longer attend.".to_owned(),
        now,
    );

    // Assert
    assert_eq!(cancellation.state, CancellationState::Requested);
    assert!(!cancellation.seats_released);
    assert_eq!(cancellation.created_at, now);
    assert_eq!(cancellation.updated_at, now);
}

#[test]
fn cancellation_serialization_matches_the_public_contract() {
    // Arrange
    let now = session_start() - Duration::hours(48);

    // Act
    let cancellation = Cancellation::requested(
        CancellationId::new(1).unwrap(),
        OrderId::new(7).unwrap(),
        "I can no longer attend.".to_owned(),
        now,
    );

    let body = serde_json::to_value(&cancellation).unwrap();

    // Assert
    assert_eq!(
        body,
        json!({
            "cancellationId": "can_1",
            "orderId": "ord_7",
            "reason": "I can no longer attend.",
            "state": "REQUESTED",
            "seatsReleased": false,
            "createdAt": "2027-07-08T20:00:00Z",
            "updatedAt": "2027-07-08T20:00:00Z"
        })
    );

    let restored = serde_json::from_value::<Cancellation>(body).unwrap();

    assert_eq!(restored, cancellation);
}
