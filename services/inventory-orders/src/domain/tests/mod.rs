//! Domain unit tests with a shared hold fixture (L21).

use super::Hold;
use serde_json::json;

mod cancellation;
mod hold;
mod identifiers;
mod money;
mod order;

fn hold() -> Hold {
    serde_json::from_value(json!({
        "holdId": "hold_7", "sessionId": "ses_1", "customerId": "usr_anna",
        "items": [{"seatId": "seat_a1", "priceTierId": "tier_1",
                   "unitPrice": {"amount": "8.00", "currency": "EUR"}}],
        "total": {"amount": "8.00", "currency": "EUR"}, "state": "ACTIVE",
        "createdAt": "2027-07-10T18:00:00Z", "expiresAt": "2027-07-10T18:10:00Z", "version": 1
    }))
    .unwrap()
}
