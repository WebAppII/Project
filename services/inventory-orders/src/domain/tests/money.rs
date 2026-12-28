//! EUR parsing and conversion to integer cents.

use crate::domain::{Money, money::price};

#[test]
fn parses_eur_prices_to_cents_with_strict_validation() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let regular = price("12.34", "EUR");
    let zero = price("0.00", "EUR");
    let foreign_currency = price("1.00", "USD");

    // Assert
    assert_eq!(regular, Some(1234));
    assert_eq!(zero, Some(0));
    assert_eq!(foreign_currency, None);

    for amount in [
        "1",
        "01.00",
        ".00",
        "1.0",
        "1.000",
        "-1.00",
        "1.a0",
        "18446744073709551616.00",
        "184467440737095516.16",
    ] {
        // Act
        let actual = price(amount, "EUR");

        // Assert
        assert_eq!(actual, None, "{amount}");
    }
}

#[test]
fn eur_amounts_round_trip_through_cents() {
    // Arrange
    let snapshot = serde_json::json!({"amount":"16.05","currency":"EUR"});

    // Act
    let amount: Money = serde_json::from_value(snapshot.clone()).unwrap();

    // Assert
    assert_eq!(amount.cents(), 1605);
    assert_eq!(serde_json::to_value(amount).unwrap(), snapshot);
}

#[test]
fn money_rejects_invalid_snapshots() {
    // Arrange
    use serde_json::json;

    for value in [
        json!({"amount":"1.00","currency":"USD"}),
        json!({"amount":"1.0","currency":"EUR"}),
        json!({"amount":"1.00","currency":"EUR","extra":0}),
        json!({"amount":1,"currency":"EUR"}),
    ] {
        // Act
        let actual = serde_json::from_value::<Money>(value);

        // Assert
        assert!(actual.is_err());
    }
}

#[test]
fn adding_cents_is_exact() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual = Money::eur(10).checked_add(Money::eur(20));

    // Assert
    assert_eq!(actual, Some(Money::eur(30)));
}

#[test]
fn adding_cents_rejects_overflow() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let actual = Money::eur(u64::MAX).checked_add(Money::eur(1));

    // Assert
    assert_eq!(actual, None);
}

#[test]
fn largest_amount_round_trips_without_rounding() {
    // Arrange (inline inputs or shared fixtures)

    // Act
    let money = Money::parse("184467440737095516.15", "EUR").unwrap();

    // Assert
    assert_eq!(money.cents(), u64::MAX);
    assert_eq!(
        serde_json::to_value(money).unwrap()["amount"],
        "184467440737095516.15"
    );
}
