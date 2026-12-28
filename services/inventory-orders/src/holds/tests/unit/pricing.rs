//! Generated baskets exercise the production pricing and order conversion code (L21).

use crate::domain::{CustomerId, Hold, HoldId, HoldState, Order, OrderId, SeatId, SessionId};
use crate::holds::service::build_hold_items;
use crate::inventory::SessionInventory;
use crate::test_support::{open_inventory, seat};
use chrono::{DateTime, Duration, Utc};
use rand::{RngExt, SeedableRng, rngs::StdRng};

fn check_total(prices: &[u64]) {
    let mut raw = open_inventory(prices.len());
    let mut requested = Vec::new();
    for (index, &cents) in prices.iter().enumerate() {
        raw["seats"][index]["unitPrice"]["amount"] =
            format!("{}.{:02}", cents / 100, cents % 100).into();
        requested.push(SeatId::new(seat(index + 1)).unwrap());
    }
    let config: SessionInventory = serde_json::from_value(raw).unwrap();
    let (items, total) = build_hold_items(&config, &requested).unwrap();
    let now = DateTime::<Utc>::from_timestamp(1_800_000_000, 0).unwrap();
    let hold = Hold {
        hold_id: HoldId::new(1).unwrap(),
        customer_id: CustomerId::new("customer-1").unwrap(),
        session_id: SessionId::new("s1").unwrap(),
        items,
        total,
        state: HoldState::Converted,
        created_at: now,
        expires_at: now + Duration::minutes(10),
        version: HoldState::Converted.version(),
    };
    let order = Order::awaiting_payment(OrderId::new(1).unwrap(), &hold, now);

    // Use a wider accumulator independent of the production Money implementation.
    let expected: u128 = prices.iter().copied().map(u128::from).sum();
    let lines: u128 = order
        .items
        .iter()
        .map(|line| u128::from(line.unit_price.cents()))
        .sum();
    assert_eq!(order.items.len(), prices.len());
    assert_eq!(lines, expected, "prices: {prices:?}");
    assert_eq!(u128::from(order.total.cents()), lines, "prices: {prices:?}");
}

#[test]
fn generated_order_totals_equal_the_sum_of_their_lines() {
    // Arrange
    const MAX: u64 = u64::MAX / 10;
    check_total(&[0]);
    check_total(&[1, 99, 100, 101]);
    check_total(&[MAX; 10]);

    // A fixed seed makes a failing basket reproducible (L21).
    let mut rng = StdRng::seed_from_u64(20261214);

    // Act + Assert
    for size in 1..=10 {
        for _ in 0..50 {
            let prices: Vec<u64> = (0..size).map(|_| rng.random_range(0..=MAX)).collect();
            check_total(&prices);
        }
    }
}
