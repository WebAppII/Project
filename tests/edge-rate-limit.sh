#!/usr/bin/env bash
# Checks the rate limit of the HTTP edge in front of Catalogue (infra/compose/haproxy.cfg, L24) on a running stack:
#   1. writes beyond CATALOGUE_EDGE_WRITE_LIMIT in 10 s get a 429 problem document with Retry-After
#   2. reads keep their own budget, so they still reach Catalogue meanwhile
# Unauthenticated POSTs are enough: the edge counts them before Catalogue answers 401, and they change nothing.
set -euo pipefail

CATALOGUE_URL="${CATALOGUE_URL:-http://localhost:8081}"
WRITE_LIMIT="${CATALOGUE_EDGE_WRITE_LIMIT:-30}"

work_dir="$(mktemp -d)"
trap 'rm -rf "${work_dir}"' EXIT

status=""
for ((attempt = 1; attempt <= WRITE_LIMIT + 1; attempt++)); do
  status="$(curl -sS -o "${work_dir}/body" -D "${work_dir}/headers" -w '%{http_code}' \
    -X POST -H 'Content-Type: application/json' --data '{}' "${CATALOGUE_URL}/events")"
  if [[ "${status}" == "429" ]]; then break; fi
done

if [[ "${status}" != "429" ]]; then
  echo "ERROR: ${attempt} writes within 10 s were not refused with 429 (last status ${status})" >&2
  exit 1
fi
echo "Write ${attempt} was refused with 429"

header() { grep -i "^$1:" "${work_dir}/headers" | head -1 | cut -d: -f2- | tr -d ' \r'; }

if [[ "$(header Content-Type)" != "application/problem+json" ]]; then
  echo "ERROR: the 429 is not a problem document (Content-Type: $(header Content-Type))" >&2
  exit 1
fi
if ! [[ "$(header Retry-After)" =~ ^[0-9]+$ ]]; then
  echo "ERROR: the 429 has no valid Retry-After header" >&2
  exit 1
fi
python3 - "${work_dir}/body" <<'EOF'
import json, sys
problem = json.load(open(sys.argv[1], encoding="utf-8"))
expected = {"status": 429, "code": "rate_limited", "instance": "/events"}
wrong = {key: problem.get(key) for key, value in expected.items() if problem.get(key) != value}
missing = [key for key in ("type", "title", "detail") if not problem.get(key)]
if wrong or missing:
    sys.exit(f"ERROR: unexpected 429 problem document: wrong {wrong}, missing {missing}")
EOF

# Exercise the edge on the exhausted write budget. No authenticated write is sent.
check_edge_id() {
  local expected="$1"
  shift
  local result
  result="$(curl -sS --max-time 10 -o "$work_dir/body" -D "$work_dir/headers" -w '%{http_code}' \
    -X POST -H 'Content-Type: application/json' --data '{}' "$@" "$CATALOGUE_URL/events")"
  [[ "$result" == 429 && "$(header Retry-After)" == 10 ]] || {
    echo "Expected HTTP 429 with Retry-After 10, got $result" >&2
    return 1
  }
  python3 - "$work_dir/body" "$(header X-Request-Id)" "$expected" <<'PYID'
import json, sys, uuid
path, actual, expected = sys.argv[1:]
with open(path, encoding="utf-8") as f:
    problem = json.load(f)
if not actual or problem.get("requestId") != actual or problem.get("code") != "rate_limited":
    sys.exit("Missing or inconsistent 429 correlation ID")
if expected:
    if actual != expected:
        sys.exit("Valid correlation ID changed")
elif str(uuid.UUID(actual)) != actual:
    sys.exit("Expected a generated UUID")
PYID
}

check_edge_id 'edge-test_1.2' -H 'X-Request-Id: edge-test_1.2'
check_edge_id ''
check_edge_id '' -H 'X-Request-Id: unsafe/id'
check_edge_id '' -H 'X-Request-Id: first' -H 'X-Request-Id: second'
check_edge_id '' -H "X-Request-Id: $(printf '%0129d' 0)"
echo "429 correlation IDs verified"

read_status="$(curl -sS -o /dev/null -w '%{http_code}' "${CATALOGUE_URL}/events")"
if [[ "${read_status}" != "200" ]]; then
  echo "ERROR: a read after the write budget was exhausted answered ${read_status}, expected 200" >&2
  exit 1
fi
echo "The 429 is a problem document with Retry-After, and reads keep their own budget"
