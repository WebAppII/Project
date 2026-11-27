# WA2 Ticketing Platform — E2E Demo & CI

End-to-end integration across **Catalogue** (Spring Boot, port `8081`), **Inventory & Orders** (Rust/Axum, port `8082`), and **Keycloak** (port `8080`).

## Prerequisites

- **Docker & Docker Compose** (recommended for full stack: 2 PostgreSQL DBs + Keycloak + both services)
- **Python 3.10+** (for `tests/run-e2e.sh`)

## Quick Start (Clean Checkout Demo)

1. **Start the full stack** (PostgreSQL databases, Keycloak realm, Catalogue, Inventory & Orders):

   ```bash
   docker compose up -d --build
   ```
   *(If `compose.yaml` is under `infra/compose/`, run `docker compose -f infra/compose/compose.yaml up -d --build`.)*

2. **Run the full E2E suite** (1-customer flow + 50 concurrent attempts on the same seat):

   ```bash
   bash tests/run-e2e.sh
   ```

### Running Individual Demo Scenarios

```bash
# Single-customer flow: DRAFT session -> READY -> hold -> PENDING_PAYMENT order
bash tests/run-e2e.sh -k test_single_customer_end_to_end_flow

# 50 concurrent attempts on the same seat -> exactly 1 hold (201) and 1 order
bash tests/run-e2e.sh -k test_50_concurrent_attempts_same_seat_produce_one_order
```

## Environment Variables

| Variable | Default | Description |
| --- | --- | --- |
| `CATALOGUE_URL` | `http://localhost:8081` | Base URL for Catalogue service |
| `INVENTORY_URL` | `http://localhost:8082` | Base URL for Inventory & Orders service |
| `KEYCLOAK_URL` | `http://localhost:8080` | Base URL for Keycloak |
| `KEYCLOAK_REALM` | `ticketing` | Keycloak realm name |
| `KEYCLOAK_CLIENT_ID` | `ticketing-cli` | OIDC client ID used for password grant |
| `ORGANISER_USERNAME` / `ORGANISER_PASSWORD` | `organiser` / `organiser` | Organiser credentials in Keycloak |
| `CUSTOMER_USERNAME` / `CUSTOMER_PASSWORD` | `customer` / `customer` | Customer credentials in Keycloak |
| `USE_MOCK_JWT` | `0` | Set to `1` only for local dev without Keycloak |
| `WAIT_SECONDS` | `90` | Service startup wait timeout in `tests/run-e2e.sh` |

## CI Workflow

The GitHub Actions workflow **M3 integration** ([m3.yml](.github/workflows/m3.yml)) boots the Docker Compose stack and runs `bash tests/run-e2e.sh`.
