#!/usr/bin/env bash
# Seeds the Compose stack with load-test data and runs the k6 load test of the Catalogue public reads (L22).
#
# Requires the stack of infra/compose/compose.yaml to be up. k6 sends the traffic of a whole crowd from one
# address, which the per-client rate limits of the HTTP edge would refuse: the script recreates only the
# http-edge container with the limits raised, and puts back the limits it found when it ends, even after a
# failure or an interruption. The other containers and the data are left as they are.
#
# Variables:
#   MODE          spike (default: the test with targets) or stress (steps up the rate to find the knee)
#   BASE_URL      Catalogue as seen by k6 (default http://localhost:8081, through the HTTP edge)
#   SKIP_SEED     set to 1 to keep the data already in the database
#   COMPOSE_FILE  Compose file of the stack; COMPOSE_PROJECT_NAME is honoured as usual by docker compose
#   ENV_FILE      env file to pass with --env-file, if the stack was started with one; by default Compose
#                 reads infra/compose/.env (README, section 2)
# Any other k6 setting of tests/load/catalogue-reads.js (PEAK_RATE, TARGET_P99_MS, ...) is passed through.
# Requires k6 (README, section 1).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/../.." && pwd)"

MODE="${MODE:-spike}"
BASE_URL="${BASE_URL:-http://localhost:8081}"
COMPOSE_FILE="${COMPOSE_FILE:-${ROOT_DIR}/infra/compose/compose.yaml}"
RESULTS_DIR="${SCRIPT_DIR}/results"
WAIT_SECONDS="${WAIT_SECONDS:-120}"
# Far above any rate the test offers, so the edge never refuses it and the test measures Catalogue
RAISED_EDGE_LIMIT=1000000

case "${MODE}" in
  spike | stress) ;;
  *) echo "ERROR: MODE must be spike or stress, got '${MODE}'" >&2; exit 2 ;;
esac

if ! command -v k6 > /dev/null; then
  echo "ERROR: k6 is not installed (see README, section 1)" >&2
  exit 1
fi

compose=(docker compose -f "${COMPOSE_FILE}")
if [[ -n "${ENV_FILE:-}" ]]; then compose+=(--env-file "${ENV_FILE}"); fi

# ---- the rate limits of the HTTP edge ------------------------------------------------------------------

edge_container="$("${compose[@]}" ps -q http-edge)"
if [[ -z "${edge_container}" ]]; then
  echo "ERROR: the http-edge container is not running: start the stack first (README, section 2)" >&2
  exit 1
fi

# Value of the variable [1] in the environment of the running http-edge container
edge_env() {
  docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "${edge_container}" \
    | sed -n "s/^$1=//p"
}
original_read_limit="$(edge_env CATALOGUE_EDGE_READ_LIMIT)"
original_write_limit="$(edge_env CATALOGUE_EDGE_WRITE_LIMIT)"

# Recreates only http-edge (--no-deps) with the limits [1] (reads) and [2] (writes). An empty limit is left
# unset, so the default of compose.yaml applies: HAProxy would refuse to start with an empty one.
set_edge_limits() {
  local unset=() assign=()
  if [[ -n "$1" ]]; then assign+=("CATALOGUE_EDGE_READ_LIMIT=$1"); else unset+=(-u CATALOGUE_EDGE_READ_LIMIT); fi
  if [[ -n "$2" ]]; then assign+=("CATALOGUE_EDGE_WRITE_LIMIT=$2"); else unset+=(-u CATALOGUE_EDGE_WRITE_LIMIT); fi
  env ${unset[@]+"${unset[@]}"} ${assign[@]+"${assign[@]}"} "${compose[@]}" up -d --no-deps http-edge
}

restore_edge_limits() {
  echo "Restoring the rate limits of the HTTP edge (reads ${original_read_limit:-default}, writes ${original_write_limit:-default})..."
  set_edge_limits "${original_read_limit}" "${original_write_limit}" \
    || echo "WARNING: could not restore the rate limits of the HTTP edge: recreate http-edge by hand" >&2
}

if [[ "${original_read_limit}" == "${RAISED_EDGE_LIMIT}" && "${original_write_limit}" == "${RAISED_EDGE_LIMIT}" ]]; then
  echo "The rate limits of the HTTP edge are already raised"
else
  echo "Raising the rate limits of the HTTP edge for the test (they were: reads ${original_read_limit:-default}, writes ${original_write_limit:-default})..."
  # Registered before the change, so the limits come back also if the test fails or is interrupted
  trap restore_edge_limits EXIT
  set_edge_limits "${RAISED_EDGE_LIMIT}" "${RAISED_EDGE_LIMIT}"
fi

# ---- the run -------------------------------------------------------------------------------------------

# The readiness probe goes through the HTTP edge too, so this also waits for the recreated HAProxy
echo "Waiting for Catalogue at ${BASE_URL} (timeout: ${WAIT_SECONDS}s)..."
deadline=$((SECONDS + WAIT_SECONDS))
until curl -fsS -o /dev/null --max-time 2 "${BASE_URL}/actuator/health/readiness"; do
  if (( SECONDS >= deadline )); then
    echo "ERROR: Catalogue is not ready at ${BASE_URL}" >&2
    exit 1
  fi
  sleep 2
done

if [[ "${SKIP_SEED:-0}" != "1" ]]; then
  echo "Seeding the catalogue database with tests/load/seed-catalogue.sql..."
  "${compose[@]}" exec -T catalogue-db \
    psql -v ON_ERROR_STOP=1 -q \
    -U "${CATALOGUE_DB_USER:-catalogue}" -d "${CATALOGUE_DB_NAME:-catalogue_db}" \
    < "${SCRIPT_DIR}/seed-catalogue.sql"
fi

mkdir -p "${RESULTS_DIR}"

# Settings of the script read from the environment, forwarded explicitly to k6
k6_env=(-e "MODE=${MODE}" -e "BASE_URL=${BASE_URL}")
for name in BASELINE_RATE BASELINE_DURATION_S PEAK_RATE PEAK_DURATION_S TARGET_P95_MS TARGET_P99_MS \
            STRESS_START_RATE STRESS_STEP_RATE STRESS_MAX_RATE STRESS_STEP_S; do
  if [[ -n "${!name:-}" ]]; then k6_env+=(-e "${name}=${!name}"); fi
done

echo "Running the ${MODE} load test against ${BASE_URL}..."
k6 run "${k6_env[@]}" --summary-export "${RESULTS_DIR}/summary-${MODE}.json" "${SCRIPT_DIR}/catalogue-reads.js"
