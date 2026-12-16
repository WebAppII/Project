# ADR-004: Synchronous vs. asynchronous communication

## Context

A session can become `READY` only after Inventory & Orders has stored
its seat configuration. The internal HTTP call can fail temporarily, so
Catalogue needs to retain the work and track the outcome.

## Decision

Session publication uses asynchronous provisioning to decouple the
client request from the availability and response time of Inventory
& Orders (L27).

Catalogue sets the session to `PROVISIONING` and adds an outbox entry
in the same database transaction. It then returns `202 Accepted` with
a `Location` header pointing to the session resource (L11, L27).

A background worker retrieves pending outbox entries and sends the
seat configuration through an authenticated, idempotent
`PUT /internal/sessions/{sessionId}/inventory` (L11).

The HTTP call runs outside any database transaction (L19).
After successful provisioning, the worker marks the session `READY`
and the outbox entry `COMPLETED` in a new transaction.

Transient failures are retried with exponential backoff and jitter,
up to a configured limit. The session remains `PROVISIONING` between
attempts. If the failure is permanent or the retry limit is reached,
the worker marks both the session and the outbox entry as `FAILED`
(L13, L27).

## Rejected

- **Synchronous provisioning in the publication request.** The client
  would wait for Inventory & Orders, so a temporary outage there would
  delay or fail the publication request itself (L27).

## Consequences

The client can check the provisioning status through
`GET /sessions/{sessionId}` (L11).

Catalogue is responsible for tracking provisioning attempts,
scheduling retries, and recording permanent failures (L27).
