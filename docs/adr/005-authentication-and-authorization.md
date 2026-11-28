# ADR-005: Authentication and authorization

## Context

The two services need to identify callers and check their permissions.
Catalogue's worker needs permission to provision inventory. Customers
need permission to create holds and orders, and access to those
resources is limited to their owner.

## Decision

Keycloak issues access tokens. Catalogue validates them with Spring
Security, and Inventory & Orders validates them with `jsonwebtoken`.
Both services check the token signature, issuer, audience, and expiry.

The Catalogue worker obtains a service token through the OAuth 2.0
client credentials grant. Inventory & Orders requires the
`INVENTORY_PROVISIONER` role for internal provisioning and the
`CUSTOMER` role for hold and order operations. It uses the customer
token's subject to associate holds and orders with their owner.

## Rejected

- **Using the organiser's token for provisioning.** The background worker
  needs its own identity and permission to provision inventory after the
  publication request has returned.

## Consequences

Both services must keep their expected issuer, audiences, and role
mappings aligned with Keycloak. The end-to-end suite verifies that
Inventory & Orders returns `401 Unauthorized` for a provisioning request
without a token and `403 Forbidden` for one with a valid customer token
that lacks the `INVENTORY_PROVISIONER` role.
