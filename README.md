# M3 — Local Testing Guide

This milestone verifies an end-to-end workflow across Catalogue (Kotlin/Spring Boot) and Inventory & Orders (Rust/Axum). Catalogue publishes a screening and sends its seat configuration to Inventory & Orders. A customer can then reserve seats and convert the hold into an order in `PENDING_PAYMENT`.

Run the commands from the repository root. The credentials in `.env.example` are for local development only.

See [Architecture decisions](docs/adr/DECISIONS.md) for the rationale behind the M3 design.

## Table of Contents

1. [Run service tests](#1-run-service-tests)
2. [Start the stack](#2-start-the-stack)
3. [Run the end-to-end suite](#3-run-the-end-to-end-suite)
4. [Verify provisioning permissions](#4-verify-provisioning-permissions)
5. [Stop the stack](#5-stop-the-stack)

## 1. Run service tests

1. Select Java 17 for the Catalogue Gradle tests. On Windows, if `JAVA_HOME` in your user settings points to Java 17, run:

   ```powershell
   $env:JAVA_HOME = [Environment]::GetEnvironmentVariable('JAVA_HOME', 'User')
   $env:PATH = "$env:JAVA_HOME\bin;$env:PATH"
   & "$env:JAVA_HOME\bin\java.exe" -version
   ```

2. Run the Catalogue tests and the Inventory & Orders Rust tests.

   **Windows PowerShell**

   ```powershell
   Push-Location services\catalogue
   .\gradlew.bat test --no-daemon
   Pop-Location

   cargo test --locked --manifest-path services\inventory-orders\Cargo.toml
   ```

   **macOS and Linux**

   ```bash
   (cd services/catalogue && ./gradlew test --no-daemon)
   cargo test --locked --manifest-path services/inventory-orders/Cargo.toml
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

1. With the stack running, execute the suite.

   **Windows PowerShell**

   ```powershell
   python -m venv .venv-e2e
   .\.venv-e2e\Scripts\python.exe -m pip install -r tests\requirements.txt
   .\.venv-e2e\Scripts\python.exe -m pytest -v tests\e2e.py
   ```

   **macOS, Linux, and CI**

   ```bash
   bash tests/run-e2e.sh
   ```

2. Check that the result is `5 passed`. The suite verifies:
   1. The expected subject and roles in Keycloak access tokens.
   2. A `401` response from the internal provisioning endpoint when the token is missing.
   3. A `403` response from the same endpoint when a customer token is used.
   4. The flow from screening publication through seat reservation to an order in `PENDING_PAYMENT`.
   5. One winning hold, 49 conflicts, and one order when 50 concurrent requests target the same seat. With Keycloak enabled, the requests use the same customer account and distinct idempotency keys.

3. To run only the Keycloak token test from Windows PowerShell, use:

   ```powershell
   $env:KEYCLOAK_URL = 'http://localhost:8080'
   .\.venv-e2e\Scripts\python.exe -m pytest -v tests\e2e.py::test_keycloak_user_tokens_include_subject_and_roles
   ```

   The GitHub Actions workflow **M3 integration** starts the stack and runs the same suite.

## 4. Verify provisioning permissions

1. `PUT /internal/sessions/{sessionId}/inventory` returns `401 Unauthorized` when the token is missing and `403 Forbidden` when a customer token is used. The E2E suite checks both responses and their `application/problem+json` format.
2. The Catalogue worker uses a service token to send the seat configuration. Inventory & Orders returns `201 Created` on the first valid submission and `200 OK` on an identical retry. After a successful response, Catalogue marks the screening as `READY`.

## 5. Stop the stack

1. Stop the containers after the demo:

   ```bash
   docker compose --env-file .env.example -p m3-demo -f infra/compose/compose.yaml down
   ```

2. To keep the local databases for the next run, use `down` without `-v`.
