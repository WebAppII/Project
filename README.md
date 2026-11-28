# M3 — Local Testing Guide

This milestone verifies an end-to-end workflow across Catalogue (Kotlin/Spring Boot) and Inventory & Orders (Rust/Axum). Catalogue publishes a screening and sends its seat configuration to Inventory & Orders. A customer can then reserve seats and convert the hold into an order in `PENDING_PAYMENT`.

Run the commands from the repository root. The credentials in `.env.example` are for local development only.

See [Architecture decisions](docs/adr/DECISIONS.md) for the rationale behind the M3 design.

## Table of Contents

1. [Run unit and integration tests](#1-run-unit-and-integration-tests)
2. [Start the stack](#2-start-the-stack)
3. [Run the end-to-end suite](#3-run-the-end-to-end-suite)
4. [Verify provisioning permissions](#4-verify-provisioning-permissions)
5. [Stop the stack](#5-stop-the-stack)

## 1. Run unit and integration tests

Catalogue uses Kotlin/JUnit and JaCoCo to require 99% line coverage of the service code; the generated `main` launcher is excluded because Spring context startup is verified by integration tests, and the margin leaves out the accessors Kotlin generates for request DTO properties, which the application never calls. Inventory & Orders uses `cargo-llvm-cov` to require 99% line coverage of the Rust service logic, with four test threads set in `services/inventory-orders/.cargo/config.toml` because every database test starts its own PostgreSQL container; the process entrypoint and OS signal handler are excluded from the unit-coverage denominator as process-boundary code. The end-to-end stack exercises service startup and API behavior, while signal delivery remains an OS/runtime integration concern. The PostgreSQL integration tests use Testcontainers, so Docker must be running.

Catalogue requires JDK 17. Set `JAVA_HOME` to that JDK before running Gradle; the Homebrew commands below explicitly select it on macOS, even if another Java version is the system default.

   **Windows PowerShell**

   ```powershell
   Push-Location services\catalogue
   .\gradlew.bat test jacocoTestCoverageVerification --no-daemon
   Pop-Location

   rustup component add llvm-tools-preview
   cargo install cargo-llvm-cov --locked
   Push-Location services\inventory-orders
   cargo llvm-cov --locked --summary-only `
     --fail-under-lines 99 -- --include-ignored
   Pop-Location
   ```

   **macOS and Linux**

   ```bash
   # macOS with Homebrew; run brew install openjdk@17 first if needed
   export JAVA_HOME="$(brew --prefix openjdk@17)/libexec/openjdk.jdk/Contents/Home"
   export PATH="$JAVA_HOME/bin:$PATH"

   (cd services/catalogue && bash ./gradlew test jacocoTestCoverageVerification --no-daemon)

   # Install once
   rustup component add llvm-tools-preview
   cargo install cargo-llvm-cov --locked

   (cd services/inventory-orders && cargo llvm-cov --locked --summary-only \
     --fail-under-lines 99 -- --include-ignored)
   ```

## 2. Start the stack

1. With Docker running, build and start Catalogue, Inventory & Orders, Keycloak, and both PostgreSQL databases.

   ```bash
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml up -d --build --wait
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml ps
   ```

2. To check the services from Windows PowerShell, run:

   ```powershell
   (Invoke-RestMethod 'http://localhost:8081/actuator/health').status
   (Invoke-RestMethod 'http://localhost:8082/health').status
   (Invoke-RestMethod 'http://localhost:8080/realms/ticketing/.well-known/openid-configuration').issuer
   ```

   Both health checks should report `UP`. The Keycloak issuer should end with `/realms/ticketing`.

3. To check that Catalogue can reach Inventory & Orders over the Docker network, run:

   ```bash
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml exec -T catalogue curl -fsS http://inventory-orders:8082/health
   ```

   The response should contain `"status":"UP"`.

## 3. Run the end-to-end suite

The cross-service end-to-end tests are Kotlin/JUnit tests in Catalogue; they call the real Catalogue, Inventory & Orders, and Keycloak HTTP APIs. With the stack running, execute:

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

2. The suite verifies:
   1. The expected subject and roles in Keycloak access tokens.
   2. `401` for missing credentials and `403` for a customer token on the internal provisioning endpoint.
   3. The flow from session publication through seat reservation to an order in `PENDING_PAYMENT`.
   4. Exactly one successful hold, 49 conflicts, and one order for 50 concurrent attempts on the same seat.

   The GitHub Actions workflow **CI** (`.github/workflows/ci.yml`) runs unit, PostgreSQL integration, contract, coverage, and e2e suites.

## 4. Verify provisioning permissions

1. `PUT /internal/sessions/{sessionId}/inventory` returns `401 Unauthorized` when the token is missing and `403 Forbidden` when a customer token is used. The E2E suite checks both responses and their `application/problem+json` format.
2. The Catalogue worker uses a service token to send the seat configuration. Inventory & Orders returns `201 Created` on the first valid submission and `200 OK` on an identical retry. After a successful response, Catalogue marks the screening as `READY`.

## 5. Stop the stack

1. Stop the containers after the demo:

   ```bash
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml down
   ```

2. To keep the local databases for the next run, use `down` without `-v`.
