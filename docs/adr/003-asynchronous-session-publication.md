# ADR-003: Asynchronous session publication

## Context

A session can become `READY` only after Inventory & Orders has stored
its seat configuration. The internal HTTP call can fail temporarily, so
Catalogue needs to retain the work and track the outcome.

## Decision

Catalogue sets the session to `PROVISIONING` and adds an outbox entry
in the same database transaction. It then returns `202 Accepted`.

A worker reads the outbox and sends the seat configuration through an
authenticated `PUT /internal/sessions/{sessionId}/inventory`. The HTTP
call runs outside the database transaction. After a successful response,
Catalogue marks the session `READY` and the outbox entry `COMPLETED`
in a new transaction.

## Rejected

- **Synchronous provisioning in the publication request.** The client
  would wait for Inventory & Orders, so a temporary outage there would
  delay or fail the publication request itself.

## Consequences

Catalogue can acknowledge the request promptly and retry provisioning
after a temporary failure. Inventory & Orders returns `201 Created` for
a new configuration, `200 OK` for an identical retry, and `409 Conflict`
if the session already has a different configuration.

The client reads the session again to check whether it is `READY`.
Catalogue maintains the outbox and tracks retry attempts.
