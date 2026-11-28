# ADR-002: Technology stacks and persistence

## Context

M3 spans two services implemented with different technology stacks.
Catalogue manages related entities such as events, sessions, venues,
and seating plans. Inventory & Orders must keep seat availability
consistent when multiple customers request seats concurrently.

## Decision

Catalogue uses Kotlin and Spring Boot, with Spring Data JPA for data
access. Inventory & Orders uses Rust and Axum, with SQLx to execute
explicit SQL queries. Its service layer defines the transaction
boundaries, and its persistence layer executes queries within them.

Both services use versioned SQL migrations. Catalogue applies them with
Flyway, and Inventory & Orders applies them with SQLx.

## Rejected

- **Explicit SQL for all Catalogue persistence.** This would require
  more manual mapping of Catalogue's entities and relationships.

## Consequences

JPA reduces manual mapping. Catalogue needs to control how it loads
related entities to avoid unnecessary queries. SQLx makes the queries,
locks, and updates explicit. Inventory & Orders must maintain those
queries alongside the schema.
