# ADR-006: API versioning

## Context

Catalogue and Inventory & Orders need a consistent way for clients
to select an API version while keeping resource URLs stable.

## Decision

Both services use the `X-API-Version` request header. Header-based
versioning keeps resource URLs stable and allows the SPA to select
the API version explicitly (L11).

Version `1.0` is currently supported and is used by default when
the header is omitted (L07). Unsupported versions return
`400 Bad Request`.

## Rejected

- **Versioning in the URL path.** Clients would need to change the
  resource URLs they call when switching API versions, including
  endpoints whose behaviour remains unchanged (L11).

- **Versioning through media types.** Encoding the API version in
  the `Accept` header through custom media types has limited support
  in common development tools (L11).

## Consequences

Clients can keep the same resource URLs when switching API versions.
Clients that need to select a specific version must send `X-API-Version`.

The API version is not visible in the URL, making debugging less
straightforward (L11).

Both OpenAPI contracts document the header, its default value,
and the response to unsupported versions.
