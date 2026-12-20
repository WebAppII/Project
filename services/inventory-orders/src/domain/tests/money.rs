//! EUR parsing and conversion to integer cents (L30).

use crate::domain::{Money, money::price};

#[test]
fn parses_eur_prices_to_cents_with_strict_validation() {
    assert_eq!(price("12.34", "EUR"), Some(1234));
    assert_eq!(price("0.00", "EUR"), Some(0));
    assert_eq!(price("1.00", "USD"), None);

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
        assert_eq!(price(amount, "EUR"), None, "{amount}");
    }
}

#[test]
fn eur_amounts_round_trip_through_cents() {
    let snapshot = serde_json::json!({"amount":"16.05","currency":"EUR"});
    let amount: Money = serde_json::from_value(snapshot.clone()).unwrap();

    assert_eq!(amount.cents(), 1605);
    assert_eq!(serde_json::to_value(amount).unwrap(), snapshot);
}

#[test]
fn money_rejects_invalid_snapshots() {
    use serde_json::json;
    for value in [
        json!({"amount":"1.00","currency":"USD"}),
        json!({"amount":"1.0","currency":"EUR"}),
        json!({"amount":"1.00","currency":"EUR","extra":0}),
        json!({"amount":1,"currency":"EUR"}),
    ] {
        assert!(serde_json::from_value::<Money>(value).is_err());
    }
}

#[test]
fn adding_cents_is_exact() {
    assert_eq!(
        Money::eur(10).checked_add(Money::eur(20)),
        Some(Money::eur(30))
    );
}

#[test]
fn adding_cents_rejects_overflow() {
    assert_eq!(Money::eur(u64::MAX).checked_add(Money::eur(1)), None);
}

#[test]
fn largest_amount_round_trips_without_rounding() {
    let money = Money::parse("184467440737095516.15", "EUR").unwrap();
    assert_eq!(money.cents(), u64::MAX);
    assert_eq!(
        serde_json::to_value(money).unwrap()["amount"],
        "184467440737095516.15"
    );
}
