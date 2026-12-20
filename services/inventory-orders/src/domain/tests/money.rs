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
    assert_eq!(Money::eur(1605).amount, "16.05");
    assert_eq!(Money::eur(1605).cents(), Some(1605));
}
