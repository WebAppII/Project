# ADR-006: API versioning

## Context

Catalogue and Inventory & Orders need a consistent way for clients
to select an API version while keeping resource URLs stable.

## Decision

Both services use the `X-API-Version` request header (L11).
Version `1.0` is supported and is used when the header is omitted.
Unsupported versions return `400 Bad Request`.

## Rejected

- **Versioning in the URL path.** Clients would need to change the
  resource URLs they call when switching API versions.

## Consequences

Clients can keep the same resource URLs when switching API versions.
Clients that need to select a specific version must send `X-API-Version`.
Both OpenAPI contracts document the header and its default.
