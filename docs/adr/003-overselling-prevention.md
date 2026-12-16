# ADR-003: Overselling prevention

## Context

A customer can request multiple seats in one hold. Several customers
may request the same seat at the same time. The service must prevent
overselling, enforce a limit of 10 seats across active holds per customer
and session, and keep seats reserved for an order after the original
hold expires.

## Decision

Hold creation and conversion acquire a transaction-scoped advisory
lock for each customer-session pair to enforce the limit of 10 seats
across active holds (L19).

Row-level locks are acquired using `FOR NO KEY UPDATE` in ascending
seat ID order to coordinate competing claims and prevent deadlocks
caused by inconsistent lock acquisition order (L19).

A composite primary key on `(session_id, seat_id)` ensures that
at most one claim exists per seat within a session, providing a
database-level guarantee against duplicate allocation (L19).

Order creation commits the order, hold conversion, seat claim updates,
and a durable StartPayment task in a single transaction (L15, L19).
When a hold is converted into an order, its seat claims no longer
expire, keeping the seats reserved while payment is pending.

Idempotency keys allow clients to retry the same hold or order creation
request and receive the original result while the corresponding
idempotency record remains valid (L11).

## Rejected

- **Locking the entire session.** Requests for different seats would
  wait for each other even when they belong to different customers
  (L15).

- **Locking an entire row or section.** Customers requesting different
  seats within the same row or section would be unnecessarily
  serialized (L15).

- **Seat aggregate with a saga per basket.** Reserving each seat
  in a separate transaction would require compensating transactions
  to release previously reserved seats if one reservation fails
  (L15, L30).

- **Locking only the requested seats.** Concurrent requests by the same
  customer for different seats could exceed the limit of 10 seats
  across active holds within the same session.

## Consequences

Requests competing for the same seat are processed in sequence.
Different customers can reserve different seats in the same session
concurrently. Requests by the same customer within a session are
serialized to enforce the active hold limit.

Order creation leaves the order in `PENDING_PAYMENT` with a durable
payment initiation task. Seats assigned to the order remain reserved
beyond the original hold expiry while payment is pending.
