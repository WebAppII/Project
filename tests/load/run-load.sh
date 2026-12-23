#!/usr/bin/env bash
# Seeds the Compose stack with load-test data and runs the k6 load test of the Catalogue public reads (L22).
#
# Requires the stack of infra/compose/compose.yaml to be up. Variables:
#   MODE          spike (default: the test with targets) or stress (steps up the rate to find the knee)
#   BASE_URL      Catalogue as seen by k6 (default http://localhost:8081, through the HTTP edge)
#   SKIP_SEED     set to 1 to keep the data already in the database
#   COMPOSE_FILE  Compose file of the stack; COMPOSE_PROJECT_NAME is honoured as usual by docker compose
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

case "${MODE}" in
  spike | stress) ;;
  *) echo "ERROR: MODE must be spike or stress, got '${MODE}'" >&2; exit 2 ;;
esac

if ! command -v k6 > /dev/null; then
  echo "ERROR: k6 is not installed (see README, section 1)" >&2
  exit 1
fi

# The readiness probe goes through the HTTP edge too, so this also waits for HAProxy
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
  docker compose -f "${COMPOSE_FILE}" exec -T catalogue-db \
    psql -v ON_ERROR_STOP=1 -q \
    -U "${CATALOGUE_DB_USER:-catalogue}" -d "${CATALOGUE_DB_NAME:-catalogue_db}" \
    < "${SCRIPT_DIR}/seed-catalogue.sql"
fi

mkdir -p "${RESULTS_DIR}"

# Settings of the script read from the environment, forwarded explicitly to k6
k6_env=(-e "MODE=${MODE}" -e "BASE_URL=${BASE_URL}")
for name in BASELINE_RATE PEAK_RATE PEAK_DURATION_S TARGET_P95_MS TARGET_P99_MS \
            STRESS_START_RATE STRESS_STEP_RATE STRESS_MAX_RATE STRESS_STEP_S; do
  if [[ -n "${!name:-}" ]]; then k6_env+=(-e "${name}=${!name}"); fi
done

echo "Running the ${MODE} load test against ${BASE_URL}..."
k6 run "${k6_env[@]}" --summary-export "${RESULTS_DIR}/summary-${MODE}.json" "${SCRIPT_DIR}/catalogue-reads.js"
