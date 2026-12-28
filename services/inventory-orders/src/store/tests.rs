//! Tests for snapshot serialization and SQLx error conversion (L21).

use super::{ServiceError, encode};
use serde::{Serialize, Serializer};

#[test]
fn a_snapshot_serialization_failure_is_a_database_error() {
    // Arrange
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

    // Act
    let is_expected_error = matches!(
        &outcome,
        Err(ServiceError::Database(error))
            if error.to_string() == "snapshot cannot be serialized"
    );

    // Assert
    assert!(
        is_expected_error,
        "expected a database error, got {outcome:?}"
    );
}

#[test]
fn converts_database_errors_to_service_errors() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let error = ServiceError::from(sqlx::Error::RowNotFound);

    // Assert
    assert!(matches!(
        error,
        ServiceError::Database(source)
            if matches!(source.downcast_ref::<sqlx::Error>(), Some(sqlx::Error::RowNotFound))
    ));
}
