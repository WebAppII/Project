//! Collect provisioning violations before writing inventory (L16).

use super::SessionInventory;
use crate::service::FieldViolation;
use std::collections::HashSet;
use validator::{Validate, ValidationErrors, ValidationErrorsKind};

// -----------------------------------------------------------------------------
// Validated inventory (L16)
// -----------------------------------------------------------------------------

/// The private field keeps unvalidated configurations out of provisioning (L16).
#[derive(Debug)]
pub(crate) struct ValidatedInventory(SessionInventory);

impl ValidatedInventory {
    pub(super) fn configuration(&self) -> &SessionInventory {
        &self.0
    }
}

impl TryFrom<SessionInventory> for ValidatedInventory {
    type Error = Vec<FieldViolation>;

    fn try_from(config: SessionInventory) -> Result<Self, Self::Error> {
        validate_configuration(&config)?;
        Ok(Self(config))
    }
}

// -----------------------------------------------------------------------------
// Field-level validation errors (L13, L16)
// -----------------------------------------------------------------------------

/// Map validator errors to the field paths and codes exposed by the API.
fn collect_fields(errors: &ValidationErrors, prefix: &str, out: &mut Vec<FieldViolation>) {
    for (name, kind) in errors.errors() {
        let field = match name.as_ref() {
            "configuration_version" => "configurationVersion",
            "event_id" => "eventId",
            "organiser_id" => "organiserId",
            "venue_id" => "venueId",
            "plan_id" => "planId",
            "seat_id" => "seatId",
            "price_tier_id" => "priceTierId",
            other => other,
        };
        let path = format!("{prefix}{field}");
        match kind {
            ValidationErrorsKind::Field(rules) => {
                for rule in rules {
                    let (code, detail) = match (field, rule.code.as_ref()) {
                        ("configurationVersion", "range") => {
                            ("invalid_value", "must be at least 1")
                        }
                        ("seats", "length") => ("invalid_size", "must contain at least one seat"),
                        (_, "length") => ("required", "must not be empty"),
                        _ => ("invalid_value", "invalid field value"),
                    };
                    out.push(FieldViolation::new(path.clone(), code, detail));
                }
            }
            ValidationErrorsKind::List(items) => {
                for (i, nested) in items {
                    collect_fields(nested, &format!("{path}[{i}]."), out);
                }
            }
            ValidationErrorsKind::Struct(nested) => {
                collect_fields(nested, &format!("{path}."), out)
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Cross-field and collection validation (L16)
// -----------------------------------------------------------------------------

/// Sales must open before closing and close no later than the session start.
fn validate_sales_window(config: &SessionInventory, violations: &mut Vec<FieldViolation>) {
    if config.sales_open_at >= config.sales_close_at {
        violations.push(FieldViolation::new(
            "salesOpenAt",
            "invalid_range",
            "must be earlier than salesCloseAt",
        ));
    }
    if config.sales_close_at > config.starts_at {
        violations.push(FieldViolation::new(
            "salesCloseAt",
            "invalid_range",
            "must not be later than startsAt",
        ));
    }
}

/// Check seat ID uniqueness and report currency and amount errors independently.
fn validate_seats(config: &SessionInventory, violations: &mut Vec<FieldViolation>) {
    let mut unique = HashSet::new();
    for (index, seat) in config.seats.iter().enumerate() {
        if !seat.seat_id.is_empty() && !unique.insert(seat.seat_id.as_str()) {
            violations.push(FieldViolation::new(
                format!("seats[{index}].seatId"),
                "duplicate",
                format!("seat '{}' appears more than once", seat.seat_id),
            ));
        }
        if seat.unit_price.currency != "EUR" {
            violations.push(FieldViolation::new(
                format!("seats[{index}].unitPrice.currency"),
                "invalid_value",
                "must be EUR",
            ));
        }
        if !seat.unit_price.valid_amount() {
            violations.push(FieldViolation::new(
                format!("seats[{index}].unitPrice.amount"),
                "invalid_format",
                "must be a decimal amount with two fractional digits",
            ));
        }
    }
}

// -----------------------------------------------------------------------------
// Configuration validation
// -----------------------------------------------------------------------------

/// Return the configuration version or violations sorted by field path (L16).
pub(super) fn validate_configuration(
    config: &SessionInventory,
) -> Result<i64, Vec<FieldViolation>> {
    let mut violations = Vec::new();
    if let Err(errors) = config.validate() {
        collect_fields(&errors, "", &mut violations);
    }

    // Collect independent violations even when individual field checks fail (L16).
    validate_sales_window(config, &mut violations);
    validate_seats(config, &mut violations);

    if violations.is_empty() {
        Ok(config.configuration_version)
    } else {
        violations.sort_by(|a, b| a.field.cmp(&b.field));
        Err(violations)
    }
}
