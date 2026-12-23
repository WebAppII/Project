# Ticketing Platform — Milestone 3

Group-03 · Web Applications 2

The goal of M3 is to develop one feature working end to end across two services in two stacks, with its tests passing in CI.
It was decided to implement the M3 feature across the **Catalogue** and **Inventory & Orders** services as follows:

1. An **organiser** creates a venue, a seating plan, an event and a session in **Catalogue**
   (Kotlin, Spring Boot), then asks for the session to be published.
2. Catalogue sends the seat configuration to **Inventory & Orders** (Rust, Axum) through a synchronous,
   authenticated call with a timeout, and marks the session `READY` when it is confirmed.
3. A **customer** holds seats for ten minutes and turns the hold into an order in `PENDING_PAYMENT`.
   At most one active hold can reserve a seat at a time, even under concurrent requests.

The implemented components are:

| Component          | Stack                               | URL on your machine                |
| ------------------ | ----------------------------------- | ---------------------------------- |
| Catalogue          | Kotlin 2.3, Spring Boot 4.1, JDK 21 | http://localhost:8081              |
| Inventory & Orders | Rust 1.94, Axum 0.8, SQLx 0.9       | http://localhost:8082              |
| Keycloak           | Keycloak 26.7                       | http://localhost:8080              |
| Databases          | PostgreSQL 18, one per service      | `localhost:5433`, `localhost:5434` |

## Contents

1. [Prerequisites](#1-prerequisites)
2. [Start the backend](#2-start-the-backend)
3. [Check that everything is up](#3-check-that-everything-is-up)
4. [Implemented APIs](#4-implemented-apis)
5. [Run the automated tests](#5-run-the-automated-tests)
6. [Stop and clean up](#6-stop-and-clean-up)

## 1. Prerequisites

Docker with Compose is enough to start the backend. The other tools are used
for the health checks in section 3 and the automated tests in section 5.

| Tool                                                                      | Needed for                                             | Check with                       |
| ------------------------------------------------------------------------- | ------------------------------------------------------ | -------------------------------- |
| Docker Desktop (Windows, macOS) or Docker Engine (Linux), with Compose v2 | everything                                             | `docker compose version`         |
| `curl` and `jq`                                                           | Section 3 (`curl` is also required for section 5.3)    | `curl --version`, `jq --version` |
| Python 3                                                                  | Section 5.3 (prepare the Keycloak realm for E2E tests) | `python3 --version`              |
| JDK 21                                                                    | section 5 (Catalogue tests, end-to-end suite)          | `java -version`                  |
| Rust 1.94 via `rustup`                                                    | Section 5.2 (Inventory & Orders tests)                 | `cargo --version`                |
| k6 1.0 or later                                                           | Section 5.5 (load test)                                | `k6 version`                     |

The commands of this guide are bash commands: run them in the terminal on Linux and macOS, and in
Git Bash on Windows.

`jq` is not included in Git Bash nor in macOS: install it with `winget install jqlang.jq` (Windows,
then open a new Git Bash), `brew install jq` (macOS) or the package manager of your Linux distribution.
k6 is installed the same way: `winget install k6 --source winget`, `brew install k6`, or the package of
your distribution (see the k6 installation guide).

Ports 8080, 8081, 8082, 5433 and 5434 must be free.

## 2. Start the backend

Start Docker Desktop and wait until it reports that the engine is running (on Linux, start the Docker
daemon). The first time only, create the settings of the local stack from the example file:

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

`infra/compose/.env` holds the credentials of the local stack: throwaway values, for local development and the
CI runner only, and git ignores the file. Compose reads it by itself, since it sits next to `compose.yaml`, so
no command needs `--env-file`. `compose.yaml` has no default for the secrets (database passwords, Keycloak
admin password, client secrets), and the Keycloak realm reads the client secrets from the environment at
import, so no secret is written in the compose file or in the realm (L24): without the `.env` file Compose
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

Catalogue calls Inventory & Orders with an access token obtained through the client credentials grant. The token represents the `catalogue-service account`, which has the `INVENTORY_PROVISIONER` role.

## 4. Implemented APIs

These are the operations implemented for M3. The [OpenAPI documents](docs/openapi/) describe the whole
API designed in M2; the operations not listed here belong to the next milestones.

**Catalogue** — http://localhost:8081

| Method and path                          | Caller                                                                          | Description                                                                                                                                          |
| ---------------------------------------- | ------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `POST /venues`                           | organiser, admin                                                                | Creates a venue owned by the caller.                                                                                                                 |
| `POST /venues/{venueId}/seating-plans`   | owner, admin                                                                    | Creates a seating plan of the venue, with its seats.                                                                                                 |
| `POST /events`                           | organiser, admin                                                                | Creates an event, in `DRAFT` or `PUBLISHED`.                                                                                                         |
| `POST /events/{eventId}/sessions`        | owner, admin                                                                    | Creates a session of the event in `DRAFT`: venue, plan, dates, sales window, price tiers and seat prices.                                            |
| `GET /sessions/{sessionId}`              | Anyone for a `READY` session of a `PUBLISHED` event. Otherwise, owner or admin. | Returns the session, its state, and its `ETag`.                                                                                                      |
| `POST /sessions/{sessionId}/publication` | owner, admin                                                                    | Starts the publication (`202`, state `PROVISIONING`); the inventory is provisioned in the background, then the session is `READY`. Needs `If-Match`. |
| `GET /actuator/health`                   | anyone                                                                          | Health check.                                                                                                                                        |

**Inventory & Orders** — http://localhost:8082

| Method and path                                | Caller                                             | Description                                                                                                               |
| ---------------------------------------------- | -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `PUT /internal/sessions/{sessionId}/inventory` | Bearer token with the `INVENTORY_PROVISIONER` role | Stores the session's seats and prices (`201`). An identical retry returns `200`. A different configuration returns `409`. |
| `GET /sessions/{sessionId}/seats`              | anyone                                             | Seat map of a session, paginated: each seat with its price and status (`FREE`, `HELD`).                                   |
| `POST /sessions/{sessionId}/holds`             | customer                                           | Holds 1 to 10 seats for ten minutes, all or none (`201`); a seat already taken answers `409`.                             |
| `GET /holds/{holdId}`                          | the customer who owns it                           | Returns the hold with its state (`ACTIVE`, `EXPIRED`, `CONVERTED`).                                                       |
| `POST /orders`                                 | the customer who owns the hold                     | Turns an active hold into an order in `PENDING_PAYMENT` (`201`).                                                          |
| `GET /orders/{orderId}`                        | the customer who owns it                           | Returns the order with its items, total and state.                                                                        |
| `GET /health`                                  | anyone                                             | Health check.                                                                                                             |

All implemented `POST` operations, including session publication, require an
`Idempotency-Key` (a UUID). With the default configuration, retrying an identical
request with the same key within 24 hours returns the original result. Reusing
the key with different request data is rejected. API errors use RFC 9457 problem
documents (`application/problem+json`).

The HTTP edge in front of Catalogue limits the requests of each client address over 10 seconds: 200 reads
(`GET`, `HEAD`, `OPTIONS`) and 30 writes by default, with separate budgets. A client over its budget gets
`429` with `Retry-After: 10` and the problem code `rate_limited`, without reaching Catalogue. The limits are
set with `CATALOGUE_EDGE_READ_LIMIT` and `CATALOGUE_EDGE_WRITE_LIMIT` when the stack starts.

## 5. Run the automated tests

The database tests of both services start their own PostgreSQL 18 in Docker with Testcontainers, so
Docker must be running; they do not use the stack of section 2.

### 5.1 Catalogue (unit, PostgreSQL integration and contract tests)

Set `JAVA_HOME` to a JDK 21, then:

```bash
(cd services/catalogue && bash ./gradlew test --no-daemon)
```

The build ends with `BUILD SUCCESSFUL`; the report is in
`services/catalogue/build/reports/tests/test/index.html`, and the coverage report in
`services/catalogue/build/reports/jacoco/test/html/index.html`.

### 5.2 Inventory & Orders (unit, PostgreSQL integration and contract tests)

```bash
(cd services/inventory-orders && cargo test --locked -- --include-ignored)
```

`--include-ignored` also runs the tests that need Docker, which are skipped by a plain `cargo test`.
The run ends with `test result: ok`. The same tests with a coverage summary, as in CI:

```bash
(cd services/inventory-orders && cargo install cargo-llvm-cov --locked)   # once
(cd services/inventory-orders && cargo llvm-cov --locked --summary-only -- --include-ignored)
```

### 5.3 End-to-end suite (both services and Keycloak)

The default Keycloak realm disables the password grant. For local E2E tests,
start a separate Compose project with a temporary realm that enables the grant
for `ticketing-cli`. If the stack from section 2 is using the default ports,
stop it first.

Run these commands from the repository root with Bash and Python 3:

```bash
export KEYCLOAK_REALM_IMPORT_DIR="$(mktemp -d)"
python3 tests/prepare-keycloak-e2e.py "$KEYCLOAK_REALM_IMPORT_DIR"
docker compose -p m3-e2e -f infra/compose/compose.yaml up -d --build --wait
bash tests/run-e2e.sh --rerun-tasks
```

Keep the temporary realm directory available while the E2E stack is running.

The Kotlin/JUnit suite checks responses from documented Catalogue and Inventory & Orders
operations against their OpenAPI contracts. It also checks request bodies after a `2xx`
response. The suite covers five scenarios:

1. Keycloak issues tokens for the organiser and the customer with the expected subject and role.
2. The internal provisioning endpoint of Inventory & Orders answers `401` without a token and `403` with
   a customer token, as problem documents.
3. The M3 workflow: publication, `READY`, a hold of two seats, an order in `PENDING_PAYMENT`.
4. Fifty concurrent holds of one seat: one succeeds and 49 get `409 seat_already_reserved`.
5. Axum exposes the active HTTP methods declared in the Inventory & Orders OpenAPI contract.

### 5.4 Continuous integration

The [CI workflow](.github/workflows/ci.yml) runs the automated checks on GitHub Actions
for configured branches and for pull requests targeting `main`. Its steps are:

1. **Set-up**: installs the toolchains needed to build and test both services.
2. **Rust static checks** — Checks formatting with `cargo fmt` and treats Clippy warnings as errors.
3. **Stack**: starts the backend with Docker Compose, as in section 2.
4. **Catalogue tests**: the tests of 5.1.
5. **Inventory & Orders tests**: the tests of 5.2.
6. **End-to-end suite** — Runs the automated tests described in section 5.3.
   Then [edge-rate-limit.sh](tests/edge-rate-limit.sh) checks the rate limit of the HTTP edge (section 4):
   writes over the budget get a `429` problem document with `Retry-After`, while reads still pass.
7. **Container security** — Checks that Inventory & Orders runs as a non-root user with a
   read-only filesystem and dropped capabilities, then scans the exact image with Grype.
   Findings at negligible severity or higher fail the run.
8. **Reports and clean-up** — Uploads the Catalogue JaCoCo HTML report and prints the
   Rust coverage summary in the job log. On failure, it collects and uploads the
   Docker Compose logs. The clean-up step runs even if an earlier step fails.

Coverage is reported but no threshold fails the build: it is used to find untested code, not as a
target. Any failed step fails the whole run.

The same workflow holds a separate `load-test` job, which runs nightly and on demand only: see section 5.5.

### 5.5 Load test (Catalogue public reads)

The [load test](tests/load/catalogue-reads.js) drives the reads a customer makes while browsing the catalogue
when sales open: the event list and its next pages, an event, its sessions, and a session with its prices.
It uses k6 with an **open workload model** (`ramping-arrival-rate`): requests arrive at the set rate whatever the
latency, so a saturated service shows growing latency and dropped iterations instead of a slower generator.
[seed-catalogue.sql](tests/load/seed-catalogue.sql) first fills the stack with 2 000 published events and
4 000 `READY` sessions, so that pages, joins and payloads have a realistic size.

It has two modes:

- **`spike`**. One minute at 2 req/s, then a step to 200 req/s (about
  100 times the baseline, as on release day) held for 10 minutes. The targets are set before the run and checked
  on the peak only: **p95 below 200 ms, p99 below 300 ms, less than 0.1% failed requests**, and no dropped
  iterations.
- **`stress`** raises the rate by 50 req/s every minute, from 50 to 1 000 req/s, and reports p95/p99 for each
  step. The knee of that curve is the capacity of the service. The run stops once more than 5% of the requests
  fail, so it normally ends with a non-zero exit code.

The targets are our own choice: no product owner has stated them yet. They should be checked against the
knee found by a `stress` run and revised in this section when they change.

With the stack of section 2 running, from the repository root:

```bash
bash tests/load/run-load.sh              # spike
MODE=stress bash tests/load/run-load.sh  # stress
```

k6 sends all its traffic from one address, so the per-client limits of the HTTP edge (section 4) would refuse
it. The script therefore recreates only the `http-edge` container with the limits raised, and puts back the
limits it found when it ends, also after a failure or a Ctrl+C: the other containers and the data are left as
they are, and the test measures Catalogue, not the rate limiter. For a stack started under another project
name, as in section 5.3, set `COMPOSE_PROJECT_NAME` (e.g. `COMPOSE_PROJECT_NAME=m3-e2e`).

The rates and targets can be changed through the same variables, e.g. `PEAK_RATE=300 TARGET_P99_MS=250`. The k6 summary is written to
`tests/load/results/`.

The `load-test` job of the [CI workflow](.github/workflows/ci.yml) runs `spike` every night at 02:00 UTC; the
nightly run skips the other tests. Either mode can be started on demand (Actions → **CI** → **Run workflow**,
choosing `spike` or `stress` under *load_test*): the other tests run too. The job never runs on push or pull
request, so it is not part of the merge path, since the spike run takes several minutes. GitHub runs the nightly schedule from the default
branch only, so it starts once the workflow is on `main`. The load is generated on the same runner as
the stack, so the generator competes with the services for CPU: the measured latency is pessimistic, and
absolute numbers are only comparable between runs on the same kind of runner.

## 6. Stop and clean up

If you started the E2E stack in section 5.3, add `-p m3-e2e` before `down`.

```bash
docker compose -f infra/compose/compose.yaml down        # stop, keeping the data
docker compose -f infra/compose/compose.yaml down -v     # stop and delete the databases
```

After `down -v`, the next start begins with empty databases and a freshly imported Keycloak realm.
