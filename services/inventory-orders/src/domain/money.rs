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

/// The current API supports EUR only. Integer cents keep arithmetic exact (L30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Currency {
    Eur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MoneyDto", into = "MoneyDto")]
pub(crate) struct Money {
    cents: u64,
    currency: Currency,
}

/// Decimal strings preserve the HTTP contract and existing snapshots (L12, L14).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoneyDto {
    amount: String,
    currency: String,
}

impl Money {
    pub(crate) const fn eur(cents: u64) -> Self {
        Self {
            cents,
            currency: Currency::Eur,
        }
    }

    /// Reject malformed amounts and unsupported currencies at construction (L16).
    pub(crate) fn parse(amount: &str, currency: &str) -> Option<Self> {
        price(amount, currency).map(Self::eur)
    }

    pub(crate) const fn cents(self) -> u64 {
        self.cents
    }

    pub(crate) fn checked_add(self, other: Self) -> Option<Self> {
        if self.currency != other.currency {
            return None;
        }
        self.cents.checked_add(other.cents).map(Self::eur)
    }
}

impl TryFrom<MoneyDto> for Money {
    type Error = &'static str;

    fn try_from(value: MoneyDto) -> Result<Self, Self::Error> {
        Self::parse(&value.amount, &value.currency).ok_or("invalid EUR amount")
    }
}

impl From<Money> for MoneyDto {
    fn from(value: Money) -> Self {
        let cents = value.cents();
        Self {
            amount: format!("{}.{:02}", cents / 100, cents % 100),
            currency: match value.currency {
                Currency::Eur => "EUR".to_owned(),
            },
        }
    }
}
