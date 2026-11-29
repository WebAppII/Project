# ADR-004: Seat allocation and order creation

## Context

A customer can request multiple seats in one hold. Several customers
may request the same seat at the same time. The service must also enforce
the active-hold limit per customer and session and keep seats reserved
for an order after the original hold expires.

## Decision

Hold creation and hold conversion first acquire a transaction-scoped
lock for the customer and session. They then lock the basket's seat rows
in ascending seat ID order. The customer lock protects the active
hold limit, and the seat locks coordinate competing claims. A primary
key on `(session_id, seat_id)` allows at most one claim per seat.

Order creation commits the order, hold conversion, seat claim updates,
and payment initiation task in one transaction. Converting a hold clears
the temporary expiry from its seat claims. Idempotency keys let clients
retry the same hold or order creation request and receive the original
result.

## Rejected

- **Locking the entire session.** Requests for different seats would
  wait for each other even when they belong to different customers.
- **Locking only the requested seats.** Concurrent requests by the same
  customer for different seats could exceed the active hold limit.

## Consequences

Requests competing for the same seat are processed in sequence.
Different customers can reserve different seats in the same session
concurrently. Requests by the same customer within a session are
serialized to enforce the active hold limit. Seats assigned to an order
remain reserved after the original hold expires.

The M3 workflow ends with the order in `PENDING_PAYMENT` and a recorded
payment initiation task.
