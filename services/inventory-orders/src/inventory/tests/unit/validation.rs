//! Inventory deserialization and field validation (L16, L21).

use super::{parse, valid_configuration};
use crate::inventory::{SessionInventory, validation::validate_configuration};
use serde_json::{Value, json};

/// The (field, code) pairs reported for `value`, in the order of the `errors` member.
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
fn rejects_json_that_does_not_match_the_inventory_schema() {
    // Deserialization fails before field validation runs (L16).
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
fn rejects_a_non_positive_configuration_version() {
    let mut config = valid_configuration();
    config["configurationVersion"] = json!(0);
    assert_eq!(
        violations(config),
        violation("configurationVersion", "invalid_value")
    );
}

#[test]
fn rejects_sales_closing_at_opening_time() {
    let mut config = valid_configuration();
    config["salesCloseAt"] = json!("2026-01-01T10:00:00Z");
    assert_eq!(
        violations(config),
        violation("salesOpenAt", "invalid_range")
    );
}

#[test]
fn rejects_sales_closing_after_the_session_starts() {
    let mut config = valid_configuration();
    config["salesCloseAt"] = json!("2027-07-10T19:00:01Z");
    assert_eq!(
        violations(config),
        violation("salesCloseAt", "invalid_range")
    );
}

#[test]
fn rejects_an_empty_seat_list() {
    let mut config = valid_configuration();
    config["seats"] = json!([]);
    assert_eq!(violations(config), violation("seats", "invalid_size"));
}

#[test]
fn rejects_empty_inventory_identifiers() {
    for field in ["eventId", "organiserId", "venueId", "planId"] {
        let mut config = valid_configuration();
        config[field] = json!("");
        assert_eq!(violations(config), violation(field, "required"), "{field}");
    }
}

#[test]
fn rejects_seats_with_missing_required_fields() {
    for field in ["seatId", "sector", "row", "number", "priceTierId"] {
        let mut config = valid_configuration();
        config["seats"][0][field] = json!("");
        assert_eq!(
            violations(config),
            violation(&format!("seats[0].{field}"), "required"),
            "{field}"
        );
    }
}

#[test]
fn rejects_duplicate_seat_ids() {
    let mut config = valid_configuration();
    let duplicate = config["seats"][0].clone();
    config["seats"].as_array_mut().unwrap().push(duplicate);
    assert_eq!(
        violations(config),
        violation("seats[1].seatId", "duplicate")
    );
}

#[test]
fn rejects_unsupported_currencies() {
    let mut config = valid_configuration();
    config["seats"][0]["unitPrice"] = json!({"amount":"12.00","currency":"USD"});
    assert_eq!(
        violations(config),
        violation("seats[0].unitPrice.currency", "invalid_value")
    );
}

#[test]
fn rejects_invalid_price_amounts() {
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
