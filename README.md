# Ticketing Platform — Milestone 3

Group-03 · Web Applications 2

The goal of M3 is to develop one feature working end to end across two services in two stacks, with its tests passing in CI.
We have decide to implement the feature among the **Catalogue** and **Inventory & Orders** services, in particular:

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
| Inventory & Orders | Rust, Axum 0.8, SQLx 0.9            | http://localhost:8082              |
| Keycloak           | Keycloak 26.7                       | http://localhost:8080              |
| Databases          | PostgreSQL 18, one per service      | `localhost:5433`, `localhost:5434` |

## Contents

1. [Prerequisites](#1-prerequisites)
2. [Extract the archive](#2-extract-the-archive)
3. [Start the backend](#3-start-the-backend)
4. [Check that everything is up](#4-check-that-everything-is-up)
5. [Implemented APIs](#5-implemented-apis)
6. [Run the automated tests](#6-run-the-automated-tests)
7. [Walk through the M3 workflow by hand](#7-walk-through-the-m3-workflow-by-hand)
8. [Stop and clean up](#8-stop-and-clean-up)

## 1. Prerequisites

Only Docker is needed to run the backend. The other tools are needed for the walkthrough of
section 7 and for the tests of section 6.

| Tool                                                                      | Needed for                                                 | Check with                       |
| ------------------------------------------------------------------------- | ---------------------------------------------------------- | -------------------------------- |
| Docker Desktop (Windows, macOS) or Docker Engine (Linux), with Compose v2 | everything                                                 | `docker compose version`         |
| `curl` and `jq`                                                           | Sections 4 and 7 (`curl` is also required for section 6.3) | `curl --version`, `jq --version` |
| Python 3                                                                  | Section 6.3 (prepare the Keycloak realm for E2E tests)     | `python3 --version`              |
| JDK 21                                                                    | section 6 (Catalogue tests, end-to-end suite)              | `java -version`                  |
| Rust 1.94 via `rustup`                                                    | Section 6.2 (Inventory & Orders tests)                     | `cargo --version`                |

The commands of this guide are bash commands: run them in the terminal on Linux and macOS, and in
Git Bash on Windows.

`jq` is not included in Git Bash nor in macOS: install it with `winget install jqlang.jq` (Windows,
then open a new Git Bash), `brew install jq` (macOS) or the package manager of your Linux distribution.

Ports 8080, 8081, 8082, 5433 and 5434 must be free.

## 2. Extract the archive

Extract the `.zip` file and open a terminal in the extracted folder, the one that contains this
`README.md`, `infra/` and `services/`. Every command of this guide is run from there.

```bash
cd path/to/the/extracted/folder
ls          # README.md  docs/  infra/  services/  tests/ ...
```

## 3. Start the backend

Start Docker Desktop and wait until it reports that the engine is running (on Linux, start the Docker
daemon). Then build and start the whole backend with one command:

```bash
docker compose --env-file .env.example -f infra/compose/compose.yaml up -d --build --wait
```

The command builds the two service images and starts the backend. It waits for
containers with health checks to become healthy and for `http-edge` to be running. The first run downloads the base images and compiles both services, so it
takes several minutes; later runs take seconds.

`.env.example` contains the credentials of the local stack. They are for local development only.

## 4. Check that everything is up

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

Catalogue calls Inventory & Orders with its own service account (`catalogue-service`, role
`INVENTORY_PROVISIONER`), obtained with the client-credentials grant.

## 5. Implemented APIs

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

## 6. Run the automated tests

The database tests of both services start their own PostgreSQL 18 in Docker with Testcontainers, so
Docker must be running; they do not use the stack of section 3.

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
rustup component add llvm-tools-preview && cargo install cargo-llvm-cov --locked   # once
(cd services/inventory-orders && cargo llvm-cov --locked --summary-only -- --include-ignored)
```

### 6.3 End-to-end suite (both services and Keycloak)

The default Keycloak realm disables the password grant. For local E2E tests,
start a separate Compose project with a temporary realm that enables the grant
for `ticketing-cli`. If the stack from section 3 is using the default ports,
stop it first.

Run these commands from the repository root with Bash and Python 3:

```bash
export KEYCLOAK_REALM_IMPORT_DIR="$(mktemp -d)"
python3 tests/prepare-keycloak-e2e.py "$KEYCLOAK_REALM_IMPORT_DIR"
docker compose --env-file .env.example -p m3-e2e -f infra/compose/compose.yaml up -d --build --wait
bash tests/run-e2e.sh --rerun-tasks
```

Keep the temporary realm directory available while the E2E stack is running.

The Kotlin/JUnit suite checks responses from documented Catalogue and Inventory & Orders
operations against their OpenAPI contracts. It also checks request bodies after a `2xx`
response. The suite covers five scenarios:

1. Keycloak issues tokens for the organiser and the customer with the expected subject and role.
2. The internal provisioning endpoint of Inventory & Orders answers `401` without a token and `403` with
   a customer token, as problem documents.
3. The workflow of section 7: publication, `READY`, a hold of two seats, an order in `PENDING_PAYMENT`.
4. Fifty concurrent holds of one seat: one succeeds and 49 get `409 seat_already_reserved`.
5. Axum exposes the active HTTP methods declared in the Inventory & Orders OpenAPI contract.

### 6.4 Continuous integration

The [CI workflow](.github/workflows/ci.yml) runs the automated checks on GitHub Actions
for configured branches and for pull requests targeting `main`. Its steps are:

1. **Set-up**: installs JDK 21 and the Rust toolchain pinned in
   `services/inventory-orders/rust-toolchain.toml` (the same version as the Docker image).
2. **Static checks of Inventory & Orders**: `cargo fmt --check` refuses unformatted code, and
   `cargo clippy -D warnings` refuses any warning, including an `unwrap()` outside the tests.
3. **Stack**: starts the backend with Docker Compose, as in section 3.
4. **Catalogue tests**: the tests of 6.1.
5. **Inventory & Orders tests**: the tests of 6.2.
6. **End-to-end suite** — Runs the automated tests described in section 6.3.
7. **Reports and clean-up** — Uploads the Catalogue JaCoCo HTML report and prints the
   Rust coverage summary in the job log. On failure, it collects and uploads the
   Docker Compose logs. The clean-up step runs even if an earlier step fails.

Coverage is reported but no threshold fails the build: it is used to find untested code, not as a
target. Any failed step fails the whole run.

## 7. Walk through the M3 workflow by hand

These commands reproduce the M3 workflow step by step: the automated end-to-end suite of section 6
checks the same steps. Run them in order, in the same terminal, since each step reuses the variables
set by the previous ones.

### 7.1 Get the access tokens

Use the E2E stack from section 6.3 for this walkthrough. Its test realm
enables the password grant for `ticketing-cli`.

```bash
KC=http://localhost:8080; CAT=http://localhost:8081; INV=http://localhost:8082
JSON='Content-Type: application/json'

token() {
  curl -s "$KC/realms/ticketing/protocol/openid-connect/token" \
    -d grant_type=password -d client_id=ticketing-cli \
    -d username="$1" -d password="$1" | jq -r .access_token
}
ORG=$(token organiser)
CUS=$(token customer)
```

Tokens last a few minutes: if a later command answers `401`, run the last two lines again.

### 7.2 Create a venue, a seating plan, an event and a session (organiser)

Each command below sends an `Idempotency-Key`. Within the default 24-hour replay
window, repeating the same request with the same key returns the original result.

```bash
VENUE=$(curl -s -X POST "$CAT/venues" -H "Authorization: Bearer $ORG" -H "$JSON" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000001' \
  -d '{"name":"Teatro Demo","address":"1 Via Roma, Turin","timeZone":"Europe/Rome"}' | jq -r .venueId)

PLAN=$(curl -s -X POST "$CAT/venues/$VENUE/seating-plans" -H "Authorization: Bearer $ORG" -H "$JSON" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000002' \
  -d '{"name":"Main hall","seats":[
        {"seatId":"seat_a1","sector":"Main","row":"A","number":"1"},
        {"seatId":"seat_a2","sector":"Main","row":"A","number":"2"},
        {"seatId":"seat_a3","sector":"Main","row":"A","number":"3"}]}' | jq -r .planId)

EVENT=$(curl -s -X POST "$CAT/events" -H "Authorization: Bearer $ORG" -H "$JSON" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000003' \
  -d '{"title":"Demo concert","description":"M3 walkthrough","publicationState":"PUBLISHED"}' | jq -r .eventId)

SESSION=$(curl -s -X POST "$CAT/events/$EVENT/sessions" -H "Authorization: Bearer $ORG" -H "$JSON" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000004' \
  -d '{"venueId":"'"$VENUE"'","planId":"'"$PLAN"'",
       "startsAt":"2027-07-10T21:00:00+02:00","endsAt":"2027-07-10T23:00:00+02:00",
       "salesOpenAt":"2026-01-01T10:00:00+01:00","salesCloseAt":"2027-07-10T21:00:00+02:00",
       "priceTiers":[{"priceTierId":"tier_std","name":"Standard","price":{"amount":"12.00","currency":"EUR"}}],
       "seatPrices":[{"seatId":"seat_a1","priceTierId":"tier_std"},
                     {"seatId":"seat_a2","priceTierId":"tier_std"},
                     {"seatId":"seat_a3","priceTierId":"tier_std"}]}' | jq -r .sessionId)

echo "venue=$VENUE plan=$PLAN event=$EVENT session=$SESSION"
```

The four identifiers are printed. The session is in `DRAFT`, at version 1.

### 7.3 Publish the session (Catalogue → Inventory & Orders)

```bash
curl -s -X POST "$CAT/sessions/$SESSION/publication" -H "Authorization: Bearer $ORG" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000005' -H 'If-Match: "1"' | jq -c '{state}'
sleep 3
curl -s "$CAT/sessions/$SESSION" -H "Authorization: Bearer $ORG" | jq -r .state
```

Publication answers `202 Accepted` with `{"state":"PROVISIONING"}`: Catalogue records the request and
a background worker sends the seats to Inventory & Orders. A few seconds later the session is
`READY`. `If-Match` carries the version of the session, so a stale request is refused with `412`.

### 7.4 Hold two seats (customer)

```bash
curl -s "$INV/sessions/$SESSION/seats" | jq -c '[.items[] | {seatId, status}]'

HOLD=$(curl -s -X POST "$INV/sessions/$SESSION/holds" -H "Authorization: Bearer $CUS" -H "$JSON" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000006' \
  -d '{"seatIds":["seat_a1","seat_a2"]}' | jq -r .holdId)

curl -s "$INV/holds/$HOLD" -H "Authorization: Bearer $CUS" | jq -c '{holdId, state, total, expiresAt}'
curl -s "$INV/sessions/$SESSION/seats" | jq -c '[.items[] | {seatId, status}]'
```

The three seats are `FREE` at first. The hold is `ACTIVE`, costs `24.00` EUR and expires ten minutes
later; afterwards `seat_a1` and `seat_a2` are `HELD` and `seat_a3` is still `FREE`.

### 7.5 Turn the hold into an order

```bash
ORDER=$(curl -s -X POST "$INV/orders" -H "Authorization: Bearer $CUS" -H "$JSON" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000007' \
  -d '{"holdId":"'"$HOLD"'"}' | jq -r .orderId)

curl -s "$INV/orders/$ORDER" -H "Authorization: Bearer $CUS" | jq -c '{orderId, state, paymentState, total}'
```

The order is `PENDING_PAYMENT`, with the payment `NOT_STARTED` and the prices of the hold. The payment
itself belongs to milestone M4. The seats stay reserved for the order.

### 7.6 Twenty concurrent requests, one seat

Twenty requests for `seat_a3` are sent at the same time, each with its own idempotency key:

```bash
(
  CUS=$(token customer)
  export INV SESSION CUS

  seq 1 20 | xargs -P 20 -n 1 sh -c '
    curl -s -o /dev/null -w "%{http_code}\n" \
      -X POST "$INV/sessions/$SESSION/holds" \
      -H "Authorization: Bearer $CUS" \
      -H "Content-Type: application/json" \
      -H "Idempotency-Key: $(printf "00000000-0000-4000-8000-1%011d" "$1")" \
      -d "{\"seatIds\":[\"seat_a3\"]}"
  ' sh | sort | uniq -c
)
```

Exactly one request gets the seat (`201`), the other nineteen get `409 Conflict`:

```
      1 201
     19 409
```

### 7.7 Check the error response

```bash
curl -s -X POST "$INV/sessions/$SESSION/holds" -H "Authorization: Bearer $CUS" -H "$JSON" \
  -H 'Idempotency-Key: 00000000-0000-4000-8000-000000000008' \
  -d '{"seatIds":["seat_a1"]}' | jq -c '{status, code, detail}'
```

`seat_a1` is already reserved for the order, so the API returns a `409 Conflict`
as an RFC 9457 problem document (`application/problem+json`) with the code
`seat_already_reserved`.

## 8. Stop and clean up

If you started the E2E stack in section 6.3, add `-p m3-e2e` before `down`
to target that Compose project.

```bash
docker compose -f infra/compose/compose.yaml down        # stop, keeping the data
docker compose -f infra/compose/compose.yaml down -v     # stop and delete the databases
```

After `down -v`, the next start begins with empty databases and a freshly imported Keycloak realm.
