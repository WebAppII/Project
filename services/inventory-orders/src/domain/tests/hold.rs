//! Hold expiry, conversion and version changes (L11, L16).

use super::hold;
use crate::domain::{HoldState, IllegalTransition};

#[test]
fn a_stored_hold_is_converted_once_and_otherwise_expires_with_its_deadline() {
    // Arrange
    let deadline = chrono::DateTime::<chrono::Utc>::UNIX_EPOCH;
    let before = deadline - chrono::Duration::seconds(1);

    // Act
    let active = HoldState::at(false, deadline, before);
    let expired = HoldState::at(false, deadline, deadline);
    let converted = HoldState::at(true, deadline, before);
    let converted_at_deadline = HoldState::at(true, deadline, deadline);

    // Assert
    assert_eq!(active, HoldState::Active);
    assert_eq!(expired, HoldState::Expired);
    assert_eq!(converted, HoldState::Converted);
    assert_eq!(converted_at_deadline, HoldState::Converted);
}

#[test]
fn only_an_active_hold_can_be_converted() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual_value = HoldState::Active.convert();

    // Assert
    assert_eq!(actual_value, Ok(HoldState::Converted));
    for state in [
        HoldState::Expired,
        HoldState::Released,
        HoldState::Converted,
    ] {
        assert_eq!(
            state.convert(),
            Err(IllegalTransition {
                from: state,
                to: HoldState::Converted
            })
        );
    }
}

#[test]
fn a_hold_in_another_state_has_a_new_version() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let expired = hold().in_state(HoldState::Expired);

    // Assert
    assert_eq!((expired.state, expired.version), (HoldState::Expired, 2));
    assert_eq!(serde_json::to_value(&expired).unwrap()["state"], "EXPIRED");
}

/// Releasing a hold updates its state and representation version (L11, L16).
#[test]
fn a_released_hold_has_the_updated_version() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let released = hold().in_state(HoldState::Released);

    // Assert
    assert_eq!(released.state, HoldState::Released);
    assert_eq!(released.version, 2);
}
