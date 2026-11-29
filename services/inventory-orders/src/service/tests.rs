//! Unit tests for inventory validation, hold state, and error conversion (L15, L21).
//! PostgreSQL integration tests live in `db_tests.rs`.

use super::{ServiceError, SessionInventory, validate_configuration};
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

/// The configuration bound from [value], as the handler binds the request body.
fn parse(value: Value) -> SessionInventory {
    serde_json::from_value(value).expect("the fixture has the shape of a configuration")
}

/// The (field, code) pairs reported for [value], in the order of the `errors` member.
fn violations(value: Value) -> Vec<(String, &'static str)> {
    validate_configuration(&parse(value))
        .expect_err("the configuration should be refused")
        .into_iter()
        .map(|violation| (violation.field, violation.code))
        .collect()
}

fn violation(field: &str, code: &'static str) -> Vec<(String, &'static str)> {
    vec![(field.to_owned(), code)]
}

#[test]
fn accepts_complete_valid_inventory_configuration() {
    assert_eq!(validate_configuration(&parse(valid_configuration())), Ok(1));
}

#[test]
fn a_body_that_does_not_fit_the_configuration_type_is_not_bound() {
    // Missing fields, unknown fields and wrong types are refused by the binding (400), not by the rules
    let mut unknown = valid_configuration();
    unknown["note"] = json!("x");
    let mut missing_price = valid_configuration();
    missing_price["seats"][0]
        .as_object_mut()
        .unwrap()
        .remove("unitPrice");
    let mut null_tier = valid_configuration();
    null_tier["seats"][0]["priceTierId"] = Value::Null;
    let mut numeric_amount = valid_configuration();
    numeric_amount["seats"][0]["unitPrice"]["amount"] = json!(12.0);

    for value in [json!({}), unknown, missing_price, null_tier, numeric_amount] {
        assert!(serde_json::from_value::<SessionInventory>(value).is_err());
    }
}

#[test]
fn rejects_invalid_top_level_data_and_timing() {
    let mut config = valid_configuration();
    config["configurationVersion"] = json!(0);
    assert_eq!(
        violations(config),
        violation("configurationVersion", "invalid_value")
    );

    let mut config = valid_configuration();
    config["salesCloseAt"] = json!("2026-01-01T10:00:00Z");
    assert_eq!(
        violations(config),
        violation("salesOpenAt", "invalid_range")
    );

    let mut config = valid_configuration();
    config["salesCloseAt"] = json!("2027-07-10T19:00:01Z");
    assert_eq!(
        violations(config),
        violation("salesCloseAt", "invalid_range")
    );

    let mut config = valid_configuration();
    config["seats"] = json!([]);
    assert_eq!(violations(config), violation("seats", "invalid_size"));

    for field in ["eventId", "organiserId", "venueId", "planId"] {
        let mut config = valid_configuration();
        config[field] = json!("");
        assert_eq!(violations(config), violation(field, "required"), "{field}");
    }
}

#[test]
fn rejects_incomplete_duplicate_and_invalidly_priced_seats() {
    for field in ["seatId", "sector", "row", "number", "priceTierId"] {
        let mut config = valid_configuration();
        config["seats"][0][field] = json!("");
        assert_eq!(
            violations(config),
            violation(&format!("seats[0].{field}"), "required"),
            "{field}"
        );
    }

    let mut config = valid_configuration();
    let duplicate = config["seats"][0].clone();
    config["seats"].as_array_mut().unwrap().push(duplicate);
    assert_eq!(
        violations(config),
        violation("seats[1].seatId", "duplicate")
    );

    let mut config = valid_configuration();
    config["seats"][0]["unitPrice"] = json!({"amount":"12.00","currency":"USD"});
    assert_eq!(
        violations(config),
        violation("seats[0].unitPrice.currency", "invalid_value")
    );

    for amount in [
        "012.00",
        "12.0",
        "184467440737095516.00",
        "184467440737095516.16",
    ] {
        let mut config = valid_configuration();
        config["seats"][0]["unitPrice"]["amount"] = json!(amount);
        assert_eq!(
            violations(config),
            violation("seats[0].unitPrice.amount", "invalid_format"),
            "{amount}"
        );
    }
}

#[test]
fn reports_every_broken_rule_in_one_answer_sorted_by_field() {
    let mut config = valid_configuration();
    config["planId"] = json!("");
    config["configurationVersion"] = json!(0);
    config["seats"][0]["row"] = json!("");

    assert_eq!(
        violations(config),
        vec![
            ("configurationVersion".to_owned(), "invalid_value"),
            ("planId".to_owned(), "required"),
            ("seats[0].row".to_owned(), "required"),
        ]
    );
}

#[tokio::test]
async fn a_converted_hold_stays_converted_after_expiry() {
    struct ConvertedHoldReader;

    impl super::HoldReader for ConvertedHoldReader {
        async fn find_hold(
            &self,
            _hold_id: i64,
            _customer: &str,
        ) -> Result<
            Option<(
                Value,
                chrono::DateTime<chrono::Utc>,
                chrono::DateTime<chrono::Utc>,
                bool,
            )>,
            ServiceError,
        > {
            let checked_at = chrono::DateTime::<chrono::Utc>::UNIX_EPOCH;
            let expires_at = checked_at - chrono::Duration::seconds(1);
            Ok(Some((
                json!({"holdId": "hold_1"}),
                expires_at,
                checked_at,
                true,
            )))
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
    }

    let result = super::provision_inventory(
        &MissingInventory,
        "session-1",
        &parse(valid_configuration()),
    )
    .await;

    assert!(matches!(result, Err(ServiceError::InventoryNotFound)));
}
