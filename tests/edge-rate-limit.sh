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

read_status="$(curl -sS -o /dev/null -w '%{http_code}' "${CATALOGUE_URL}/events")"
if [[ "${read_status}" != "200" ]]; then
  echo "ERROR: a read after the write budget was exhausted answered ${read_status}, expected 200" >&2
  exit 1
fi
echo "The 429 is a problem document with Retry-After, and reads keep their own budget"
