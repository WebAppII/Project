#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

CATALOGUE_URL="${CATALOGUE_URL:-http://localhost:8081}"
INVENTORY_URL="${INVENTORY_URL:-http://localhost:8082}"
KEYCLOAK_URL="${KEYCLOAK_URL:-http://localhost:8080}"
KEYCLOAK_REALM="${KEYCLOAK_REALM:-ticketing}"
USE_MOCK_JWT="${USE_MOCK_JWT:-0}"
WAIT_SECONDS="${WAIT_SECONDS:-90}"
VENV_DIR="${ROOT_DIR}/.venv-e2e"

if [[ ! -d "${VENV_DIR}" ]]; then
  python3 -m venv "${VENV_DIR}"
fi

# shellcheck disable=SC1091
source "${VENV_DIR}/bin/activate"
pip install --quiet --upgrade pip
pip install --quiet -r "${SCRIPT_DIR}/requirements.txt"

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

if [[ "${USE_MOCK_JWT}" != "1" ]]; then
  wait_for_url "Keycloak" "${KEYCLOAK_URL}/realms/${KEYCLOAK_REALM}"
fi
wait_for_url "Catalogue" "${CATALOGUE_URL}/actuator/health"
wait_for_url "Inventory & Orders" "${INVENTORY_URL}/sessions/probe/seats"

export CATALOGUE_URL
export INVENTORY_URL
export KEYCLOAK_URL
export KEYCLOAK_REALM
export USE_MOCK_JWT

echo "Running E2E suite..."
pytest -v "${SCRIPT_DIR}/e2e.py" "$@"
