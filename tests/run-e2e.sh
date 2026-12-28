#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

CATALOGUE_URL="${CATALOGUE_URL:-http://localhost:8081}"
INVENTORY_URL="${INVENTORY_URL:-http://localhost:8082}"
KEYCLOAK_URL="${KEYCLOAK_URL:-http://localhost:8080}"
KEYCLOAK_REALM="${KEYCLOAK_REALM:-ticketing}"
WAIT_SECONDS="${WAIT_SECONDS:-90}"

wait_for_url() {
  local name="$1"
  local url="$2"
  local deadline=$((SECONDS + WAIT_SECONDS))
  echo "Waiting for ${name} at ${url} (timeout: ${WAIT_SECONDS}s)..."
  while (( SECONDS < deadline )); do
    if curl -s -o /dev/null --max-time 2 "${url}"; then
      echo "${name} is reachable."
      return 0
    fi
    sleep 1
  done
  echo "ERROR: ${name} did not become reachable at ${url} within ${WAIT_SECONDS}s." >&2
  return 1
}

wait_for_url "Keycloak" "${KEYCLOAK_URL}/realms/${KEYCLOAK_REALM}"
wait_for_url "Catalogue" "${CATALOGUE_URL}/actuator/health"
wait_for_url "Inventory & Orders" "${INVENTORY_URL}/sessions/probe/seats"

export CATALOGUE_URL
export INVENTORY_URL
export KEYCLOAK_URL
export KEYCLOAK_REALM

echo "Running Kotlin/JUnit cross-service E2E suite..."
(cd "${ROOT_DIR}/services/catalogue" && bash ./gradlew e2eTest --no-daemon "$@")
