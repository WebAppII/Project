# ADR-004: Seat allocation and order creation

## Context

A customer can request multiple seats in one hold. Several customers
may request the same seat at the same time. The service must also enforce
the active-hold limit per customer and session and keep seats reserved
for an order after the original hold expires.

## Decision

Hold creation and hold conversion lock the same session inventory row
in PostgreSQL. A primary key on `(session_id, seat_id)` allows at most
one claim per seat in a session.

Order creation commits the order, hold conversion, seat claim updates,
and payment initiation task in one transaction. Converting a hold clears
the temporary expiry from its seat claims. Idempotency keys let clients
retry the same hold or order creation request and receive the original
result.

## Rejected

- **Locking only the requested seats.** This would allow more concurrent
  writes within a session, but requests for different seats would need
  separate coordination to enforce the active-hold limit per customer
  and session.

## Consequences

Requests competing for the same seat check and update its availability
in sequence. Seats reserved for an order remain reserved after the
original hold expires. The session lock also serializes writes for
different seats in the same session.

The M3 workflow ends with the order in `PENDING_PAYMENT` and a recorded
payment initiation task.
