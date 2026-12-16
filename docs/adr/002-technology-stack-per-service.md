# ADR-002: Technology stack per service

## Context

Catalogue manages related entities such as events, sessions, venues,
and seating plans. Inventory & Orders must keep seat availability
consistent when multiple customers request seats concurrently.

## Decision

Catalogue uses Kotlin and Spring Boot, with Spring Data JPA for data
access. JPA reduces the manual mapping of entities and their
relationships (L17).

Inventory & Orders uses Rust and Axum, with SQLx to execute explicit
SQL queries. This provides direct control over queries, row-level
locks, and updates (L17, L19).

In both services, the service layer determines which operations must
execute atomically, while the persistence layer performs the corresponding
database operations within the same transaction (L15, L17, L19).

Both services use versioned SQL migrations. Catalogue applies them with
Flyway, and Inventory & Orders applies them with SQLx (L20).

## Rejected

- **Explicit SQL for all Catalogue persistence.** This would require
  more manual mapping of Catalogue's entities and relationships.

- **An ORM for Inventory & Orders.** Seat allocation requires explicit
  control over locking and query execution. Using SQLx keeps these
  operations visible in the persistence layer.

## Consequences

JPA reduces manual mapping. Catalogue needs to control how it loads
related entities to avoid unnecessary queries. SQLx makes the queries,
locks, and updates explicit. Inventory & Orders must maintain those
queries alongside the schema.
