# ADR-001: Service decomposition

## Context

Publishing a session involves configuring the seats and prices offered
for sale. Buying seats involves checking availability, creating holds,
and converting holds into orders. Seat claims, holds, and orders must
remain consistent when customers make concurrent requests.

## Decision

Catalogue owns venues, seating plans, events, sessions, and session sales
configuration. Inventory & Orders owns session inventory, holds, orders
and their items, and the idempotency records for hold and order creation.

Catalogue and Inventory & Orders are separated because browsing and
reservation workloads have different load profiles. Inventory and
order management remain together to preserve transactional consistency
between seat claims, holds, and orders (L03).

Each service uses its own PostgreSQL database. During publication,
Catalogue sends the seat and pricing configuration to Inventory & Orders
through an internal HTTP endpoint.

## Rejected

- **Shared database tables.** Direct access to the same tables would couple
  the services to each other's schema and make ownership of updates unclear.

- **Separate Inventory and Orders services.** Converting a hold into
  an order would require distributed coordination to preserve seat
  allocation consistency.

## Consequences

Inventory & Orders can update seat claims, holds, and orders in a single
local transaction. Publication requires coordination across the two
services. Catalogue tracks publication while Inventory & Orders prepares
the seats in its own database.
