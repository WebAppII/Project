//! Unit tests for inventory validation, hold state, and error conversion (L15, L21).
//! PostgreSQL integration tests live in `db_tests.rs`.

use super::{ServiceError, validate_configuration};
use serde_json::{Value, json};

fn valid_configuration() -> Value {
    json!({
    "configurationVersion": 1,
    "eventId": "event-1",
    "organiserId": "organiser-1",
    "venueId": "venue-1",
    "planId": "plan-1",
    "salesOpenAt": "2026-01-01T10:00:00Z",
    "salesCloseAt": "2027-07-10T19:00:00Z",
    "startsAt": "2027-07-10T19:00:00Z",
    "seats": [{
    "seatId": "seat-1",
    "sector": "Main",
    "row": "A",
    "number": "1",
    "priceTierId": "standard",
    "unitPrice": {"amount": "12.00", "currency": "EUR"}
    }]
    })
}

// ------------------------------------------------------------ service unit tests

#[test]
fn converts_database_errors_to_service_errors() {
    let error = ServiceError::from(sqlx::Error::RowNotFound);

    assert!(matches!(
    error,
    ServiceError::Database(source)
    if matches!(
    source.downcast_ref::<sqlx::Error>(),
    Some(sqlx::Error::RowNotFound)
    )
    ));
}

#[test]
fn accepts_complete_valid_inventory_configuration() {
    assert_eq!(validate_configuration(&valid_configuration()), Some(1));
}

#[test]
fn rejects_invalid_top_level_data_and_timing() {
    assert_eq!(validate_configuration(&json!({})), None);

    let mut config = valid_configuration();
    config["configurationVersion"] = json!(0);
    assert_eq!(validate_configuration(&config), None);

    let mut config = valid_configuration();
    config["salesCloseAt"] = json!("2026-01-01T10:00:00Z");
    assert_eq!(validate_configuration(&config), None);

    let mut config = valid_configuration();
    config["salesCloseAt"] = json!("2027-07-10T19:00:01Z");
    assert_eq!(validate_configuration(&config), None);

    let mut config = valid_configuration();
    config["seats"] = json!([]);
    assert_eq!(validate_configuration(&config), None);

    for field in ["eventId", "organiserId", "venueId", "planId"] {
        let mut config = valid_configuration();
        config[field] = json!("");
        assert_eq!(validate_configuration(&config), None, "{field}");
    }
}

#[test]
fn rejects_incomplete_duplicate_and_invalidly_priced_seats() {
    for field in ["seatId", "sector", "row", "number", "priceTierId"] {
        let mut config = valid_configuration();
        config["seats"][0][field] = json!("");
        assert_eq!(validate_configuration(&config), None, "{field}");
    }

    let mut config = valid_configuration();
    config["seats"][0]["priceTierId"] = Value::Null;
    assert_eq!(validate_configuration(&config), None);

    let mut config = valid_configuration();
    let duplicate = config["seats"][0].clone();
    config["seats"].as_array_mut().unwrap().push(duplicate);
    assert_eq!(validate_configuration(&config), None);

    let mut config = valid_configuration();
    config["seats"][0]
        .as_object_mut()
        .unwrap()
        .remove("unitPrice");
    assert_eq!(validate_configuration(&config), None);

    for price in [
        json!({"amount":"12.00","currency":"USD"}),
        json!({"amount":"012.00","currency":"EUR"}),
        json!({"amount":"12.0","currency":"EUR"}),
        json!({"amount":"184467440737095516.00","currency":"EUR"}),
        json!({"amount":"184467440737095516.16","currency":"EUR"}),
    ] {
        let mut config = valid_configuration();
        config["seats"][0]["unitPrice"] = price;
        assert_eq!(validate_configuration(&config), None);
    }
}

#[tokio::test]
async fn a_converted_hold_stays_converted_after_expiry() {
    struct ConvertedHoldReader;

    impl super::HoldReader for ConvertedHoldReader {
        async fn find_hold(
            &self,
            _hold_id: i64,
            _customer: &str,
        ) -> Result<Option<(Value, bool, bool)>, ServiceError> {
            let expired = true;
            let converted = true;

            Ok(Some((json!({"holdId": "hold_1"}), expired, converted)))
        }
    }

    let result = super::get_customer_hold(&ConvertedHoldReader, 1, "customer-1").await;

    assert!(matches!(result, Ok(Some((_, super::HoldState::Converted)))));
}

#[tokio::test]
async fn provisioning_reports_missing_inventory_when_the_existing_row_is_absent() {
    struct MissingInventory;

    impl super::InventoryStore for MissingInventory {
        async fn configuration(&self, _session_id: &str) -> Result<Option<Value>, ServiceError> {
            Ok(None)
        }

        async fn insert_configuration(
            &self,
            _session_id: &str,
            _configuration: &Value,
        ) -> Result<bool, ServiceError> {
            Ok(false)
        }

        async fn claimed_seats(&self, _session_id: &str) -> Result<Vec<String>, ServiceError> {
            unreachable!("Provisioning does not read seat claims")
        }
    }

    let result =
        super::provision_inventory(&MissingInventory, "session-1", &valid_configuration()).await;

    assert!(matches!(result, Err(ServiceError::InventoryNotFound)));
}
