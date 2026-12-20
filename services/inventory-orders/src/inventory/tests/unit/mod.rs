//! Shared inventory fixture for validation and provisioning tests (L21).

use crate::inventory::SessionInventory;
use serde_json::{Value, json};

mod service;
mod validation;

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

fn parse(value: Value) -> SessionInventory {
    serde_json::from_value(value).expect("fixture must match the inventory schema")
}
