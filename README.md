# Ticketing Platform — Milestone 4a

Group-03 · Web Applications 2

In this platform an organiser publishes the sessions of an event, and a customer holds seats and turns the hold
into an order. M4a consists of three parts:

1. **Payment saga design.** The path from a `PENDING_PAYMENT` order to a paid order with tickets is designed,
   with its failure handling and compensation: [ADR-005](docs/adr/005-payment-flow.md), four sequence diagrams
   and the Payments and Ticketing contracts. See [Section 5](#5-payment-saga-design).
2. **Catalogue and Inventory & Orders.** Catalogue manages venues, seating plans, events and
   sessions, and provisions the inventory of each published session. Inventory & Orders manages seat
   availability, holds, orders and sales summaries. At most one active hold or order can reserve a seat at a
   time, even under concurrent requests. See [Section 4](#4-implemented-apis).
3. **Correlation IDs.** Every request to the two services has an `X-Request-Id`, supplied by the caller or
   generated, which is returned in the response and written in the logs. It also follows the background work: the
   ID of a publication request reaches Inventory & Orders with the provisioning call, and the ID of an order
   request is saved with the task that will start its payment.

The saga is **designed, not implemented**. Payments, Ticketing, Notifications and the message broker are not part
of the stack, so an order stays in `PENDING_PAYMENT`. Creating an order already records, in the same transaction,
the task that will start its payment, but no worker consumes it yet.

The running components are:

| Component          | Stack                               | URL on your machine                |
| ------------------ | ----------------------------------- | ---------------------------------- |
| Catalogue          | Kotlin 2.3, Spring Boot 4.1, JDK 21 | http://localhost:8081              |
| Inventory & Orders | Rust 1.94, Axum 0.8, SQLx 0.9       | http://localhost:8082              |
| HTTP edge          | HAProxy 3.2                         | in front of both services          |
| Keycloak           | Keycloak 26.7                       | http://localhost:8080              |
| Databases          | PostgreSQL 18, one per service      | `localhost:5433`, `localhost:5434` |

## Contents

1. [Prerequisites](#1-prerequisites)
2. [Start the backend](#2-start-the-backend)
3. [Check that everything is up](#3-check-that-everything-is-up)
4. [Implemented APIs](#4-implemented-apis)
5. [Payment saga design](#5-payment-saga-design)
6. [Run the automated tests](#6-run-the-automated-tests)
7. [Stop and clean up](#7-stop-and-clean-up)

## 1. Prerequisites

Docker with Compose is enough to start the backend. The other tools are used
for the health checks in [Section 3](#3-check-that-everything-is-up) and the automated tests in [Section 6](#6-run-the-automated-tests).

| Tool                                                                      | Needed for                                                                                                                                                                                                                                                                                      | Check with                       |
| ------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------- |
| Docker Desktop (Windows, macOS) or Docker Engine (Linux), with Compose v2 | everything                                                                                                                                                                                                                                                                                      | `docker compose version`         |
| `curl` and `jq`                                                           | [Section 3](#3-check-that-everything-is-up) (health checks). `curl` is also required for [Section 6.3](#63-end-to-end-suite-both-services-and-keycloak), [Section 6.4](#64-continuous-integration) and [Section 6.5](#65-load-test-catalogue-public-reads) (E2E, rate limiting and load tests). | `curl --version`, `jq --version` |
| Python 3                                                                  | [Section 6.3](#63-end-to-end-suite-both-services-and-keycloak) and [Section 6.4](#64-continuous-integration) (prepare the Keycloak realm for E2E tests and validate rate-limit responses).                                                                                                      | `python3 --version`              |
| JDK 21                                                                    | [Section 6](#6-run-the-automated-tests) (Catalogue tests, end-to-end suite)                                                                                                                                                                                                                     | `java -version`                  |
| Rust 1.94 via `rustup`                                                    | [Section 6.2](#62-inventory--orders-unit-postgresql-integration-and-contract-tests) (Inventory & Orders tests)                                                                                                                                                                                  | `cargo --version`                |
| k6 1.0 or later                                                           | [Section 6.5](#65-load-test-catalogue-public-reads) (load test)                                                                                                                                                                                                                                 | `k6 version`                     |

The commands of this guide are bash commands: run them in the terminal on Linux and macOS, and in
Git Bash on Windows.

Ports 8080, 8081, 8082, 5433 and 5434 must be free.

## 2. Start the backend

Start Docker Desktop and wait until it reports that the engine is running (on Linux, start the Docker
daemon). Create the settings of the local stack from the example file:

```bash
cp .env.example infra/compose/.env
```

Then build and start the whole backend with one command:

```bash
docker compose -f infra/compose/compose.yaml up -d --build --wait
```

The command builds the two service images and starts the backend. It waits for
containers with health checks to become healthy and for `http-edge` to be running. The first run downloads the base images and compiles both services, so it
takes several minutes; later runs take seconds.

The `infra/compose/.env` file contains credentials for the local stack; these are temporary values ​​intended solely for local development and the CI runner, and the file is ignored by Git. `compose.yaml` has no default for the secrets (database passwords, Keycloak
admin password, client secrets), and the Keycloak realm reads the client secrets from the environment at
import, so no secret is written in the compose file or in the realm: without the `.env` file Compose
stops with `missing, copy .env.example to infra/compose/.env`. Any other environment supplies the same
variables from its own secret store.

## 3. Check that everything is up

```bash
docker compose -f infra/compose/compose.yaml ps
curl -s http://localhost:8081/actuator/health
curl -s http://localhost:8082/health
curl -s http://localhost:8080/realms/ticketing/.well-known/openid-configuration | jq -r .issuer
```

Containers with health checks are `healthy`, and `http-edge` is `Up`.
Both services answer `"status":"UP"`, and the issuer is
`http://localhost:8080/realms/ticketing`.

At start-up the Keycloak realm `ticketing` is imported with these users:

| User            | Password        | Role        | Used for                                      |
| --------------- | --------------- | ----------- | --------------------------------------------- |
| `organiser`     | `organiser`     | `ORGANIZER` | creating and publishing sessions in Catalogue |
| `customer`      | `customer`      | `CUSTOMER`  | holds and orders in Inventory & Orders        |
| `administrator` | `administrator` | `ADMIN`     | managing any organiser's resources            |

Two service accounts obtain their tokens through the client credentials grant:

| Client              | Role                    | Used for                                                                  |
| ------------------- | ----------------------- | ------------------------------------------------------------------------- |
| `catalogue-service` | `INVENTORY_PROVISIONER` | provisioning the inventory of a session                                   |
| `ticketing-service` | `TICKET_CONTEXT_READER` | reading the order context; configured for Ticketing, which is not running |

A third client, `inventory-readonly-test`, has no role and is used to verify that provisioning is denied.

The stack also loads demo data in Catalogue: a venue with its seating plan, a published event and a `DRAFT`
session.

## 4. Implemented APIs

The complete contracts are in the [OpenAPI documents](docs/openapi/).

**Catalogue** — http://localhost:8081

| Method and path                          | Caller                                                           | Description                                                                                                                                                                                                                               |
| ---------------------------------------- | ---------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /venues`                            | anyone                                                           | Lists the venues, paginated.                                                                                                                                                                                                              |
| `POST /venues`                           | organiser, admin                                                 | Creates a venue owned by the caller.                                                                                                                                                                                                      |
| `GET /venues/{venueId}`                  | anyone                                                           | Returns a venue.                                                                                                                                                                                                                          |
| `PUT /venues/{venueId}`                  | owner, admin                                                     | Replaces the details of a venue. Needs `If-Match`.                                                                                                                                                                                        |
| `GET /venues/{venueId}/seating-plans`    | anyone                                                           | Lists the seating plans of a venue, paginated.                                                                                                                                                                                            |
| `POST /venues/{venueId}/seating-plans`   | owner, admin                                                     | Creates a seating plan with its seats. A plan cannot be changed afterwards.                                                                                                                                                               |
| `GET /seating-plans/{planId}`            | anyone                                                           | Returns a seating plan with its seats.                                                                                                                                                                                                    |
| `GET /events`                            | anyone                                                           | Lists the `PUBLISHED` events, paginated.                                                                                                                                                                                                  |
| `POST /events`                           | organiser, admin                                                 | Creates an event in `DRAFT`.                                                                                                                                                                                                              |
| `GET /events/{eventId}`                  | anyone if `PUBLISHED`; otherwise owner, admin                    | Returns an event.                                                                                                                                                                                                                         |
| `PUT /events/{eventId}`                  | owner, admin                                                     | Replaces an event and its state: `DRAFT` to `PUBLISHED` or `ARCHIVED`, `PUBLISHED` to `ARCHIVED`. Needs `If-Match`.                                                                                                                       |
| `GET /events/{eventId}/sessions`         | anyone                                                           | Lists the `READY` sessions of a `PUBLISHED` event, paginated.                                                                                                                                                                             |
| `POST /events/{eventId}/sessions`        | owner, admin                                                     | Creates a session in `DRAFT`: venue, plan, dates, sales window, price tiers and seat prices.                                                                                                                                              |
| `GET /sessions/{sessionId}`              | anyone if `READY` in a `PUBLISHED` event; otherwise owner, admin | Returns a session with its state.                                                                                                                                                                                                         |
| `PUT /sessions/{sessionId}`              | owner, admin                                                     | Replaces the configuration of a `DRAFT` session. Needs `If-Match`.                                                                                                                                                                        |
| `POST /sessions/{sessionId}/publication` | owner, admin                                                     | Starts the publication of a session whose event is `PUBLISHED` (`202`, state `PROVISIONING`). The inventory is provisioned in the background. The session becomes `READY` on success or `FAILED` if provisioning fails. Needs `If-Match`. |
| `GET /actuator/health`                   | anyone                                                           | Health check.                                                                                                                                                                                                                             |

**Inventory & Orders** — http://localhost:8082

| Method and path                                     | Caller                                  | Description                                                                                                                                              |
| --------------------------------------------------- | --------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `PUT /internal/sessions/{sessionId}/inventory`      | `INVENTORY_PROVISIONER` service account | Stores the seats and prices of a session (`201`). An identical retry returns `200`, a different configuration `409`.                                     |
| `GET /sessions/{sessionId}/seats`                   | anyone                                  | Seat map, paginated and optionally filtered by `sector`: each seat with its price and status.                                                            |
| `POST /sessions/{sessionId}/holds`                  | customer                                | Holds 1 to 10 seats for ten minutes, all or none (`201`). A seat already taken gives `409`. A customer can hold at most 10 seats of a session at a time. |
| `GET /holds/{holdId}`                               | owner, admin                            | Returns a hold with its state (`ACTIVE`, `EXPIRED`, `RELEASED`, `CONVERTED`).                                                                            |
| `DELETE /holds/{holdId}`                            | owner                                   | Releases a hold and frees its seats (`204`). A hold already converted into an order gives `409`. `If-Match` is optional.                                 |
| `POST /orders`                                      | owner of the hold                       | Turns an active hold into an order in `PENDING_PAYMENT` (`201`).                                                                                         |
| `GET /orders`                                       | customer                                | Lists the orders of the caller, newest first, paginated.                                                                                                 |
| `GET /orders/{orderId}`                             | owner, admin                            | Returns an order with its items, total and state.                                                                                                        |
| `GET /orders/{orderId}/cancellation`                | owner, admin                            | Returns the progress of the cancellation of an order, `404` if there is none.                                                                            |
| `GET /organiser/sessions/{sessionId}/sales-summary` | organiser of the session, admin         | Counts of free, held and sold seats, and gross sales.                                                                                                    |
| `GET /internal/orders/{orderId}/ticket-context`     | `TICKET_CONTEXT_READER` service account | Order state and expected number of tickets, after checking that the order belongs to the given `customerId`.                                             |
| `GET /health`                                       | anyone                                  | Health check.                                                                                                                                            |

These rules apply to both services:

- **Idempotency.** Every `POST` in the tables requires an `Idempotency-Key` (a UUID). By default, an identical
  retry with the same key within 24 hours returns the original result; reusing the key with different data is
  rejected.
- **Concurrent updates.** Operations that need `If-Match` take the `ETag` of the last `GET`; an outdated one gives
  `412`.
- **Pagination.** Lists take `limit` and `cursor`, and return `nextCursor`, which is `null` on the last page.
- **Errors.** Both services return RFC 9457 problem details (`application/problem+json`).
- **Correlation.** Both services accept an `X-Request-Id`, or generate one, return it and write it in their logs.
  The ID of a publication request also reaches Inventory & Orders with the background provisioning call.

The HTTP edge in front of Catalogue limits the requests of each client address over 10 seconds: 200 reads
(`GET`, `HEAD`, `OPTIONS`) and 30 writes by default, with separate budgets. A client over its budget gets
`429` with `Retry-After: 10` and the problem code `rate_limited`, without reaching Catalogue. The limits are
set with `CATALOGUE_EDGE_READ_LIMIT` and `CATALOGUE_EDGE_WRITE_LIMIT` when the stack starts.

## 5. Payment saga design

[ADR-005](docs/adr/005-payment-flow.md) documents the payment saga, its states, compensations, recovery
mechanisms, rejected alternatives and comparison with the reference purchase saga presented in L30.

In short:

- **Inventory & Orders orchestrates** the saga from the persisted state of the order. Payments owns payment
  attempts, refunds and the calls to the provider. Ticketing issues the tickets.
- Inventory & Orders synchronously requests the creation of a payment attempt through `POST /payments`.
  Payments creates the provider checkout session asynchronously. Capture, void, refund and verified outcomes
  travel through a **message broker**, using transactional outboxes and inboxes.
- The provider first **authorises** the amount and captures it only after the order is confirmed.
- Verified capture is the **pivot**. Before it, compensation closes checkout when applicable and voids any
  live authorisation when safe. After it, ticket issuance is retried or escalated. Exceptional refunds are
  handled as separate operations, as described in [ADR-005](docs/adr/005-payment-flow.md).
- A **timeout does not establish a payment failure**. Seats remain reserved while the financial outcome is
  unknown, and reconciliation determines the actual provider state.

The diagrams show in blue what M4a changes with respect to M2:

| Step                               | Diagram                                                                   |
| ---------------------------------- | ------------------------------------------------------------------------- |
| Seat selection, hold and checkout  | [PDF](docs/diagrams/m4a/01-seat-selection-and-hold-management.pdf)        |
| Order creation and payment session | [PDF](docs/diagrams/m4a/02-order-creation-and-payment-session.pdf)        |
| Authorisation, capture and tickets | [PDF](docs/diagrams/m4a/03-payment-processing-and-order-fullfillment.pdf) |
| Failure handling and compensation  | [PDF](docs/diagrams/m4a/04-failure-handling-and-compensation.pdf)         |

## 6. Run the automated tests

The database tests of both services start their own PostgreSQL 18 in Docker with Testcontainers, so
Docker must be running; they do not use the stack of [Section 2](#2-start-the-backend).

### 6.1 Catalogue (unit, PostgreSQL integration and contract tests)

Set `JAVA_HOME` to a JDK 21, then:

```bash
(cd services/catalogue && bash ./gradlew test --no-daemon)
```

The build ends with `BUILD SUCCESSFUL`; the report is in
`services/catalogue/build/reports/tests/test/index.html`, and the coverage report in
`services/catalogue/build/reports/jacoco/test/html/index.html`.

### 6.2 Inventory & Orders (unit, PostgreSQL integration and contract tests)

```bash
(cd services/inventory-orders && cargo test --locked -- --include-ignored)
```

`--include-ignored` also runs the tests that need Docker, which are skipped by a plain `cargo test`.
The run ends with `test result: ok`. The same tests with a coverage summary, as in CI:

```bash
(cd services/inventory-orders && cargo install cargo-llvm-cov --locked)   # once
(cd services/inventory-orders && cargo llvm-cov --locked --summary-only -- --include-ignored)
```

### 6.3 End-to-end suite (both services and Keycloak)

The suite logs in with username and password, which the default Keycloak realm does not allow. It therefore runs
on a separate stack, with its own databases and a temporary realm that allows it. The two stacks use the same
ports: stop the one of [Section 2](#2-start-the-backend) first ([Section 7](#7-stop-and-clean-up)).

Run these commands from the repository root, all in the same terminal:

```bash
export COMPOSE_PROJECT_NAME=m4a-e2e                                      # name of the separate test stack
export KEYCLOAK_REALM_IMPORT_DIR="$(mktemp -d)"                          # temporary folder for the test realm
python3 tests/prepare-keycloak-e2e.py "$KEYCLOAK_REALM_IMPORT_DIR"       # create the realm that allows the password login
docker compose -f infra/compose/compose.yaml up -d --build --wait        # build and start the test stack
bash tests/run-e2e.sh --rerun-tasks                                      # run the tests
```

Then clean up, in this order:

```bash
docker compose -f infra/compose/compose.yaml down -v                     # delete the test stack and its databases
unset COMPOSE_PROJECT_NAME KEYCLOAK_REALM_IMPORT_DIR                     # go back to the default stack
```

The suite checks the responses against the OpenAPI contracts and covers six scenarios:

1. Keycloak issues tokens with the expected subject and role.
2. Provisioning an inventory answers `401` without a token and `403` with a customer token.
3. The purchase workflow: publication, `READY`, a hold of two seats, an order in `PENDING_PAYMENT`.
4. Fifty concurrent holds of one seat: one succeeds and 49 get `409 seat_already_reserved`.
5. The `X-Request-Id` of a publication request reaches Inventory & Orders.
6. Inventory & Orders exposes exactly the HTTP methods its contract declares as active.

### 6.4 Continuous integration

The [CI workflow](.github/workflows/ci.yml) runs on GitHub Actions for pushes to the configured branches
and for pull requests targeting `main`. Its steps are:

1. **Set-up**: installs the toolchains needed to build and test both services.
2. **Rust static checks**: checks the formatting with `cargo fmt` and treats Clippy warnings as errors.
3. **Stack**: starts the backend with Docker Compose, with the realm for the end-to-end tests.
4. **Catalogue tests**: the tests of [Section 6.1](#61-catalogue-unit-postgresql-integration-and-contract-tests).
5. **Inventory & Orders tests**: the tests of [Section 6.2](#62-inventory--orders-unit-postgresql-integration-and-contract-tests), with the coverage summary in the job log.
6. **Coverage report**: uploads the JaCoCo HTML report of Catalogue.
7. **End-to-end suite**: the tests of [Section 6.3](#63-end-to-end-suite-both-services-and-keycloak).
8. **Rate limit**: [edge-rate-limit.sh](tests/edge-rate-limit.sh) checks the HTTP edge ([Section 4](#4-implemented-apis)): writes over
   the budget get a `429` problem document with `Retry-After`, while reads still pass.
9. **Clean-up**: uploads the Docker Compose logs if a step failed, and always removes the stack.

Coverage is reported but no threshold fails the build: it is used to find untested code, not as a
target. Any failed step in the build-and-test job fails the whole run.

On pull requests targeting `main`, the [OpenAPI compatibility workflow](.github/workflows/openapi-compatibility.yml)
also compares the Catalogue and Inventory & Orders contracts with the base of the pull request, and fails on
breaking changes.

The CI workflow holds a separate `load-test` job, which runs nightly and on demand only: see [Section 6.5](#65-load-test-catalogue-public-reads).

### 6.5 Load test (Catalogue public reads)

The [load test](tests/load/catalogue-reads.js) uses k6 to simulate customers browsing the catalogue: event list,
event, sessions and prices. It first [loads test data](tests/load/seed-catalogue.sql): 2 000 events and 4 000
sessions. The data stays in the Catalogue database until `down -v` ([Section 7](#7-stop-and-clean-up)).

With the stack of [Section 2](#2-start-the-backend) running, from the repository root:

```bash
bash tests/load/run-load.sh                                 # spike: sudden peak of traffic, checked against the targets
MODE=stress bash tests/load/run-load.sh                     # stress: growing traffic, to find the limit of the service
PEAK_RATE=300 TARGET_P99_MS=250 bash tests/load/run-load.sh # spike with a different peak rate and p99 target
```

Both modes also have a short version, with about 70 seconds of traffic. It only checks that everything works: use
the full versions to judge the targets.

```bash
# short spike: 20 s at 2 req/s, then 30 s at 200 req/s
BASELINE_DURATION_S=20 PEAK_DURATION_S=30 bash tests/load/run-load.sh

# short stress: from 200 to 1 000 req/s in 5 steps
MODE=stress STRESS_START_RATE=200 STRESS_STEP_RATE=200 STRESS_STEP_S=9 bash tests/load/run-load.sh
```

After the first run, add `SKIP_SEED=1` before any of these commands to skip loading the test data again.

The full versions work as follows:

| Mode     | Traffic                                                                                        | Result                                                                                                                                 |
| -------- | ---------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `spike`  | 2 req/s for one minute, then 200 req/s for 10 minutes, with 10-second ramps up and down        | Passes if peak p95 < 200 ms and p99 < 300 ms, overall failed requests < 0.1%, successful checks > 99.9% and no iterations are dropped. |
| `stress` | From 50 to 1 000 req/s in increments of 50, with a 5-second ramp and a 60-second hold per step | Reports p95 and p99 of each step. After the first 30 seconds, the test can stop automatically if the overall failure rate reaches 5%.  |

The targets are our own choice, to be revised with the results of the `stress` runs. The k6 summary is written to
`tests/load/results/`. During the test the script raises the rate limits of the HTTP edge ([Section 4](#4-implemented-apis)), since all
the traffic comes from one address, and restores them at the end.

In CI, the `load-test` job runs `spike` every night at 02:00 UTC, once the workflow is on `main`. Either mode can
also be started by hand: Actions → **CI** → **Run workflow**. The generator shares the runner with the stack, so
compare the results only with other CI runs.

## 7. Stop and clean up

```bash
docker compose -f infra/compose/compose.yaml down        # stop, keeping the databases
docker compose -f infra/compose/compose.yaml down -v     # stop and delete the databases
```

For the stack of [Section 6.3](#63-end-to-end-suite-both-services-and-keycloak), run them with `COMPOSE_PROJECT_NAME=m4a-e2e` set.

After `down -v`, the next start begins with empty databases, plus the demo data of Catalogue. Keycloak has no
volume: its realm is imported again after every `down`.
