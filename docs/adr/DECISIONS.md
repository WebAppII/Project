# M3 — Architecture Decisions

The M3 demonstrates an end-to-end workflow across Catalogue
(Kotlin/Spring Boot) and Inventory & Orders (Rust/Axum). It starts with
screening publication and ends with an order in `PENDING_PAYMENT`.

## Table of Contents

1. [Service boundaries and database ownership](#1-service-boundaries-and-database-ownership)
2. [Persistence with JPA and SQLx](#2-persistence-with-jpa-and-sqlx)
3. [Asynchronous screening publication](#3-asynchronous-screening-publication)
4. [Seat allocation and order creation](#4-seat-allocation-and-order-creation)
5. [Authentication and authorization](#5-authentication-and-authorization)

## 1. Service boundaries and database ownership

**Decision.** Catalogue owns venues, seating plans, events, and screenings.
Inventory & Orders owns seat availability, holds, and orders. Each service
uses its own PostgreSQL database. Catalogue sends the seat configuration
to Inventory & Orders through an internal HTTP endpoint.

**Rationale.** Keeping seat claims, holds, and orders in one service lets
Inventory & Orders update them together in a single database transaction.
Catalogue retains ownership of the screening and its publication state.

**Trade-off.** Publication requires coordination across services. Catalogue
tracks provisioning while Inventory & Orders prepares the seats in its
own database.

## 2. Persistence with JPA and SQLx

**Decision.** Catalogue uses Spring Data JPA and Flyway. Inventory & Orders
uses SQLx with explicit SQL queries and versioned migrations.

**Rationale.** JPA maps Catalogue's entities and relationships to
PostgreSQL. SQLx gives Inventory & Orders direct control over the queries
and locks used for seat allocation. The service layer coordinates the
hold and order transactions, and the persistence layer executes the queries
within those transactions.

**Trade-off.** JPA reduces manual mapping and requires care when loading
related entities. SQLx makes database operations explicit and requires
maintaining queries alongside the schema.

## 3. Asynchronous screening publication

**Decision.** Catalogue records the transition to `PROVISIONING` and adds
an outbox entry in the same transaction, then returns `202 Accepted`.
A worker reads the outbox and sends the seat configuration using an
authenticated `PUT /internal/sessions/{sessionId}/inventory`. Catalogue
marks the screening `READY` after receiving a successful HTTP response.

**Rationale.** The outbox preserves the provisioning work so the worker
can retry the HTTP call if it fails. Inventory & Orders returns
`201 Created` for a new configuration, `200 OK` for an identical retry,
and `409 Conflict` for a different configuration for the same screening.

**Trade-off.** The caller reads the screening again to see when provisioning
finishes. Catalogue maintains the outbox and retry state.

## 4. Seat allocation and order creation

**Decision.** Hold creation and hold conversion lock the same session row
in PostgreSQL. A primary key on `(session_id, seat_id)` permits at most
one claim per seat in a session. Order creation commits the order, hold
conversion, seat claim updates, and payment initiation task in one
transaction.

**Rationale.** Requests competing for the same seat check and update its
availability in sequence. Converting a hold clears the temporary expiry
from its seat claims, so the original hold deadline cannot release seats
reserved for an order. Idempotency keys let clients retry hold and order
creation and receive the original result for the same request.

**Trade-off.** The session lock also serializes these writes when requests
target different seats in the same screening. The M3 workflow ends with
the order in `PENDING_PAYMENT` and a recorded payment initiation task.

## 5. Authentication and authorization

**Decision.** Keycloak issues access tokens. Catalogue uses Spring Security
and Inventory & Orders uses `jsonwebtoken` to verify them. The Catalogue
worker obtains its service token through OAuth 2.0 client credentials.
Inventory & Orders requires the `INVENTORY_PROVISIONER` role for internal
provisioning and the `CUSTOMER` role for hold and order operations.

**Rationale.** Each backend verifies the token signature and checks its
issuer, audience, and expiry. Inventory & Orders uses the customer token's
subject to associate holds and orders with their owner and enforce
ownership when those resources are read.

**Trade-off.** Both services depend on consistent Keycloak issuer, audience,
and role configuration. The end-to-end suite exercises these settings
and verifies that the internal provisioning request returns `401` when
the token is missing and `403` when a customer token is used.
