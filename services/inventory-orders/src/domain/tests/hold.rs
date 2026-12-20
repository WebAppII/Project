//! Hold expiry, conversion and version changes (L11, L16).

use super::hold;
use crate::domain::{HoldState, IllegalTransition};

#[test]
fn a_stored_hold_is_converted_once_and_otherwise_expires_with_its_deadline() {
    let deadline = chrono::DateTime::<chrono::Utc>::UNIX_EPOCH;
    let before = deadline - chrono::Duration::seconds(1);
    assert_eq!(HoldState::at(false, deadline, before), HoldState::Active);
    assert_eq!(HoldState::at(false, deadline, deadline), HoldState::Expired);
    assert_eq!(HoldState::at(true, deadline, before), HoldState::Converted);
    assert_eq!(
        HoldState::at(true, deadline, deadline),
        HoldState::Converted
    );
}

#[test]
fn only_an_active_hold_can_be_converted() {
    assert_eq!(HoldState::Active.convert(), Ok(HoldState::Converted));
    for state in [HoldState::Expired, HoldState::Converted] {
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
    let expired = hold().in_state(HoldState::Expired);

    assert_eq!((expired.state, expired.version), (HoldState::Expired, 2));
    assert_eq!(serde_json::to_value(&expired).unwrap()["state"], "EXPIRED");
}
