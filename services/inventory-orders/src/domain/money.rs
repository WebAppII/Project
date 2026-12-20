//! EUR amounts use decimal strings on the wire and integer cents for calculations (L30).

use serde::{Deserialize, Serialize};

/// Parses a EUR amount into integer cents with overflow checks.
/// Using integer minor units avoids floating-point rounding errors (L30).
pub(super) fn price(amount: &str, currency: &str) -> Option<u64> {
    if currency != "EUR" {
        return None;
    }
    let (units, cents) = amount.split_once('.')?;
    if (units.len() > 1 && units.starts_with('0'))
        || cents.len() != 2
        || !units
            .bytes()
            .chain(cents.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    units
        .parse::<u64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(cents.parse().ok()?)
}

/// An amount as published: a decimal string with two fractional digits and its currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Money {
    pub amount: String,
    pub currency: String,
}

impl Money {
    /// An amount in EUR from integer cents.
    pub(crate) fn eur(cents: u64) -> Self {
        Self {
            amount: format!("{}.{:02}", cents / 100, cents % 100),
            currency: "EUR".to_owned(),
        }
    }

    /// The amount in integer cents, or `None` when it is not a well-formed EUR amount.
    pub(crate) fn cents(&self) -> Option<u64> {
        price(&self.amount, &self.currency)
    }
}
