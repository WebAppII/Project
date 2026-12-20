//! Tests for snapshot serialization failures (L21).

use super::{ServiceError, encode};
use serde::{Serialize, Serializer};

#[test]
fn a_snapshot_serialization_failure_is_a_database_error() {
    struct UnserializableSnapshot;

    impl Serialize for UnserializableSnapshot {
        fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            Err(serde::ser::Error::custom("snapshot cannot be serialized"))
        }
    }

    let outcome = encode(&UnserializableSnapshot);
    let is_expected_error = matches!(
        &outcome,
        Err(ServiceError::Database(error))
            if error.to_string() == "snapshot cannot be serialized"
    );
    assert!(
        is_expected_error,
        "expected a database error, got {outcome:?}"
    );
}
