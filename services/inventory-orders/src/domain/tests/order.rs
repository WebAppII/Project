//! Seat and price preservation when creating an order (L15).

use super::hold;
use crate::domain::{Order, OrderId};
use chrono::{DateTime, Utc};
use serde_json::json;

#[test]
fn an_order_keeps_the_seats_and_prices_of_its_hold_and_awaits_payment() {
    // Arrange
    let now: DateTime<Utc> = "2027-07-10T18:05:00Z".parse().unwrap();

    // Act
    let order = Order::awaiting_payment(OrderId::new(9).unwrap(), &hold(), now);

    // Assert
    assert_eq!(
        serde_json::to_value(&order).unwrap(),
        json!({
            "orderId": "ord_9", "customerId": "usr_anna", "sessionId": "ses_1", "holdId": "hold_7",
            "items": [{"orderItemId": "item_9_1", "seatId": "seat_a1", "priceTierId": "tier_1",
                       "unitPrice": {"amount": "8.00", "currency": "EUR"}}],
            "total": {"amount": "8.00", "currency": "EUR"},
            "state": "PENDING_PAYMENT", "paymentId": null, "paymentState": "NOT_STARTED",
            "checkoutUrl": null, "checkoutExpiresAt": null,
            "createdAt": "2027-07-10T18:05:00Z", "updatedAt": "2027-07-10T18:05:00Z", "version": 1
        })
    );
}
