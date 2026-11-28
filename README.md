# M3 — Local Testing Guide

M3 demonstrates an end-to-end workflow across Catalogue (Kotlin/Spring
Boot) and Inventory & Orders (Rust/Axum). An organiser requests
publication of a session. Catalogue sends the seat configuration to
Inventory & Orders and marks the session `READY` after confirmation.
A customer can then reserve seats and convert the hold into an order
in `PENDING_PAYMENT`.

Run the commands from the repository root. The credentials in
`.env.example` are for local development only.

See the [architecture decision records](docs/adr/) for the design
choices behind M3.

## Table of Contents

1. [Start Docker](#1-start-docker)
2. [Run unit and integration tests](#2-run-unit-and-integration-tests)
3. [Start the stack](#3-start-the-stack)
4. [Run the end-to-end suite](#4-run-the-end-to-end-suite)
5. [Stop the stack](#5-stop-the-stack)

## 1. Start Docker

On macOS and Windows, open Docker Desktop and wait for it to start.
On Linux, make sure the Docker daemon is running. The PostgreSQL
integration tests use Testcontainers to start their database containers.

Check that the Docker engine is reachable.

```bash
docker info --format '{{.ServerVersion}}'
```

If the command prints the server version, proceed to
[step 2: Run unit and integration tests](#2-run-unit-and-integration-tests).

## 2. Run unit and integration tests

Catalogue uses Kotlin/JUnit and JaCoCo to require 99% line coverage of
the service code. The generated `main` launcher is excluded because
Spring context startup is verified by integration tests. The 99%
threshold allows the accessors Kotlin generates for request DTO
properties to remain uncovered, as the application never calls them.

Inventory & Orders uses `cargo-llvm-cov` to require 99% line coverage of the Rust service logic, with four test threads set in `services/inventory-orders/.cargo/config.toml` because every database test starts its own PostgreSQL container; the process entrypoint and OS signal handler are excluded from the Rust test build as process-boundary code. The end-to-end stack exercises service startup and API behavior, while signal delivery remains an OS/runtime integration concern. The PostgreSQL integration tests use Testcontainers, so Docker must be running.

Catalogue requires JDK 17. Set `JAVA_HOME` to that JDK before running Gradle; the Homebrew commands below explicitly select it on macOS, even if another Java version is the system default.

Run the commands for your operating system to test both services and
check that they meet the 99% line coverage threshold:

**Windows PowerShell**

Set `JAVA_HOME` to your JDK 17 installation before running Gradle.

```powershell
Push-Location services\catalogue
.\gradlew.bat test jacocoTestCoverageVerification --no-daemon
Pop-Location

# Install the Rust coverage tools once
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked

Push-Location services\inventory-orders
cargo llvm-cov --locked --summary-only `
  --fail-under-lines 99 -- --include-ignored
Pop-Location
```

**macOS**

If you use Homebrew, install JDK 17 with `brew install openjdk@17`
if needed, then select it with the `export` commands below. If you
installed JDK 17 another way, set `JAVA_HOME` to its installation directory
and start with the Gradle command.

```bash
export JAVA_HOME="$(brew --prefix openjdk@17)/libexec/openjdk.jdk/Contents/Home"
export PATH="$JAVA_HOME/bin:$PATH"

(cd services/catalogue && bash ./gradlew test jacocoTestCoverageVerification --no-daemon)

# Install the Rust coverage tools once
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked

(cd services/inventory-orders && cargo llvm-cov --locked --summary-only \
  --fail-under-lines 99 -- --include-ignored)
```

**Linux**

Set `JAVA_HOME` to your JDK 17 installation before running Gradle.

```bash
(cd services/catalogue && bash ./gradlew test jacocoTestCoverageVerification --no-daemon)

# Install the Rust coverage tools once
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked

(cd services/inventory-orders && cargo llvm-cov --locked --summary-only \
  --fail-under-lines 99 -- --include-ignored)
```

## 3. Start the stack

1. With Docker running, build and start Catalogue, Inventory & Orders, Keycloak, and both PostgreSQL databases.

   ```bash
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml up -d --build --wait
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml ps
   ```

2. Check the services from your terminal.

   **Windows PowerShell**

   ```powershell
   (Invoke-RestMethod 'http://localhost:8081/actuator/health').status
   (Invoke-RestMethod 'http://localhost:8082/health').status
   (Invoke-RestMethod 'http://localhost:8080/realms/ticketing/.well-known/openid-configuration').issuer
   ```

   **macOS and Linux**

   ```bash
   curl -fsS http://localhost:8081/actuator/health
   curl -fsS http://localhost:8082/health
   curl -fsS http://localhost:8080/realms/ticketing/.well-known/openid-configuration
   ```

   Both health checks should report `UP`. The Keycloak issuer should end
   with `/realms/ticketing`. The `curl` commands print the full JSON
   responses.

3. To check that Catalogue can reach Inventory & Orders over the Docker network, run:

   ```bash
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml exec -T catalogue curl -fsS http://inventory-orders:8082/health
   ```

   The response should contain `"status":"UP"`.

## 4. Run the end-to-end suite

The cross-service end-to-end tests are written in Kotlin with JUnit and
located in the Catalogue test suite. They send HTTP requests to the running
Catalogue, Inventory & Orders, and Keycloak services.

Keep the stack running and use the command for your operating system:

**Windows PowerShell**

```powershell
Push-Location services\catalogue
.\gradlew.bat e2eTest --no-daemon
Pop-Location
```

**macOS, Linux, and CI**

```bash
bash tests/run-e2e.sh
```

The suite verifies all four scenarios:

1. **Verify Keycloak access tokens.** Keycloak issues access tokens for
   the organiser and the customer. Both tokens contain a non-empty
   subject (`sub`) and the expected realm role (`ORGANIZER` or `CUSTOMER`).

2. **Verify provisioning permissions.** The internal provisioning
   endpoint returns `401 Unauthorized` with a `WWW-Authenticate: Bearer`
   header when the token is missing and `403 Forbidden` when a customer
   token is used. Both error responses use `application/problem+json`.

3. **Verify the flow from session publication to order creation.** An
   organiser publishes a session, and Catalogue marks it `READY` after
   Inventory & Orders provisions the seats. A customer reserves two
   seats, verifies that they are `HELD` and that the third seat remains
   `FREE`, then converts the hold into an order in `PENDING_PAYMENT`.
   The customer can retrieve the order and verify its total.

4. **Verify that concurrent requests cannot oversell a seat.** Fifty
   concurrent requests for the same seat result in one successful hold
   and 49 `409 Conflict` responses, each with the code
   `seat_already_reserved`. The successful hold is converted into an
   order in `PENDING_PAYMENT`. The contested seat remains `HELD`, and
   the other seat remains `FREE`.

The [CI workflow](.github/workflows/ci.yml) in GitHub Actions runs unit,
PostgreSQL integration, contract, and end-to-end tests and enforces the
coverage thresholds.

## 5. Stop the stack

Stop the stack after the demo.

```bash
docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml down
```

This command preserves the local database volumes for the next run.
