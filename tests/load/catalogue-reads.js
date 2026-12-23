// Load test of the public reads of Catalogue: the pages a customer browses when sales open (L22).
//
// Open workload model: requests arrive at a set rate whatever the latency, as the crowd at the opening
// instant does, so saturation shows up as growing latency and dropped iterations instead of being hidden by
// a closed loop of virtual users. Each iteration sends exactly one request, so the rate is in requests/s.
//
// Two modes, selected with MODE:
//   spike  (default) the test that can fail: a baseline, a step to the on-sale peak (about 100 times the
//          baseline, L01), held for PEAK_DURATION; the thresholds below are the targets, checked on the peak
//   stress raises the rate step by step and reports p95/p99 per step, to find capacity at the knee of the
//          latency curve; it stops once more than 5% of the requests fail
//
// k6 keeps no HTTP cache: every request reaches Catalogue, so the test measures the origin, as on a cold
// shared cache, although public reads carry Cache-Control: public, max-age=60.

import http from 'k6/http';
import { check, fail } from 'k6';
import exec from 'k6/execution';

const BASE_URL = (__ENV.BASE_URL || 'http://localhost:8081').replace(/\/$/, '');
const MODE = __ENV.MODE || 'spike';

// ---- spike: the release-day step function ------------------------------------------------------------
const BASELINE_RATE = int('BASELINE_RATE', 2);
const PEAK_RATE = int('PEAK_RATE', 200);
const BASELINE_DURATION_S = int('BASELINE_DURATION_S', 60);
const STEP_S = 10;
const PEAK_DURATION_S = int('PEAK_DURATION_S', 600);

// Targets, decided before the run (L22): at PEAK_RATE, p95 below 200 ms, p99 below 300 ms, under 0.1% errors
const TARGET_P95_MS = int('TARGET_P95_MS', 200);
const TARGET_P99_MS = int('TARGET_P99_MS', 300);

// ---- stress: steps of STRESS_STEP_RATE req/s, each held for STRESS_STEP_S --------------------------
const STRESS_START_RATE = int('STRESS_START_RATE', 50);
const STRESS_STEP_RATE = int('STRESS_STEP_RATE', 50);
const STRESS_MAX_RATE = int('STRESS_MAX_RATE', 1000);
const STRESS_STEP_S = int('STRESS_STEP_S', 60);
const STRESS_RAMP_S = 5;

const STRESS_RATES = [];
for (let rate = STRESS_START_RATE; rate <= STRESS_MAX_RATE; rate += STRESS_STEP_RATE) STRESS_RATES.push(rate);

const HEADERS = { Accept: 'application/json', 'X-API-Version': '1.0' };

export const options = MODE === 'stress' ? stressOptions() : spikeOptions();

function spikeOptions() {
  return {
    scenarios: {
      on_sale: {
        executor: 'ramping-arrival-rate',
        startRate: BASELINE_RATE,
        timeUnit: '1s',
        // Enough for responses of 1 s at 200 req/s: k6 drops iterations while it creates missing VUs
        preAllocatedVUs: 200,
        maxVUs: 500,
        stages: [
          { target: BASELINE_RATE, duration: `${BASELINE_DURATION_S}s` },
          { target: PEAK_RATE, duration: `${STEP_S}s` },
          { target: PEAK_RATE, duration: `${PEAK_DURATION_S}s` },
          { target: BASELINE_RATE, duration: `${STEP_S}s` },
        ],
      },
    },
    thresholds: {
      // Percentiles, not the mean (L04): only the requests sent while the peak is held count
      'http_req_duration{phase:peak}': [`p(95)<${TARGET_P95_MS}`, `p(99)<${TARGET_P99_MS}`],
      http_req_failed: ['rate<0.001'],
      checks: ['rate>0.999'],
      // An iteration k6 could not start, since every VU was still waiting: the offered rate was not served
      dropped_iterations: ['count==0'],
    },
    summaryTrendStats: ['avg', 'p(50)', 'p(95)', 'p(99)', 'max', 'count'],
  };
}

function stressOptions() {
  const stages = [];
  const thresholds = {
    http_req_failed: [{ threshold: 'rate<0.05', abortOnFail: true, delayAbortEval: '30s' }],
  };
  for (const rate of STRESS_RATES) {
    stages.push({ target: rate, duration: `${STRESS_RAMP_S}s` });
    stages.push({ target: rate, duration: `${STRESS_STEP_S}s` });
    // Always true: they only make k6 report the latency of each step, the points of the latency curve
    thresholds[`http_req_duration{step:${pad(rate)}}`] = ['p(99)>=0'];
    thresholds[`http_req_failed{step:${pad(rate)}}`] = ['rate>=0'];
  }
  return {
    scenarios: {
      stress: {
        executor: 'ramping-arrival-rate',
        startRate: STRESS_START_RATE,
        timeUnit: '1s',
        preAllocatedVUs: 100,
        maxVUs: 2000,
        stages,
      },
    },
    thresholds,
    summaryTrendStats: ['avg', 'p(50)', 'p(95)', 'p(99)', 'max', 'count'],
  };
}

// ---- data: discovered through the public API, so the test does not depend on how it was seeded --------

export function setup() {
  const eventIds = [];
  const cursors = [];
  let cursor = null;
  do {
    const url = `${BASE_URL}/events?limit=100${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`;
    const page = getJson(url);
    page.items.forEach((event) => eventIds.push(event.eventId));
    cursor = page.nextCursor;
    if (cursor) cursors.push(cursor);
  } while (cursor);

  if (eventIds.length === 0) {
    fail(`No published event at ${BASE_URL}: load tests/load/seed-catalogue.sql first (tests/load/run-load.sh does)`);
  }

  // The sessions of a sample of events: listing them all would take one request per event
  const sessionIds = [];
  for (const eventId of sample(eventIds, 200)) {
    getJson(`${BASE_URL}/events/${eventId}/sessions`).items.forEach((session) => sessionIds.push(session.sessionId));
  }
  if (sessionIds.length === 0) fail('No READY session found: the session reads cannot be exercised');

  console.log(`Discovered ${eventIds.length} events, ${cursors.length} page cursors, ${sessionIds.length} sessions`);
  return { eventIds, cursors, sessionIds };
}

// ---- one request per iteration, in the proportions of a customer browsing the catalogue --------------

const MIX = [
  { weight: 25, name: 'GET /events', url: () => `${BASE_URL}/events` },
  { weight: 10, name: 'GET /events?cursor', url: (d) => `${BASE_URL}/events?cursor=${encodeURIComponent(pick(d.cursors))}` },
  { weight: 25, name: 'GET /events/{eventId}', url: (d) => `${BASE_URL}/events/${pick(d.eventIds)}` },
  { weight: 20, name: 'GET /events/{eventId}/sessions', url: (d) => `${BASE_URL}/events/${pick(d.eventIds)}/sessions` },
  { weight: 20, name: 'GET /sessions/{sessionId}', url: (d) => `${BASE_URL}/sessions/${pick(d.sessionIds)}` },
];
const TOTAL_WEIGHT = MIX.reduce((sum, request) => sum + request.weight, 0);

export default function (data) {
  let roll = Math.random() * TOTAL_WEIGHT;
  const request = MIX.find((candidate) => (roll -= candidate.weight) < 0) || MIX[MIX.length - 1];
  if (request.name === 'GET /events?cursor' && data.cursors.length === 0) return;

  // `name` groups the URLs of one operation, so the metrics have one series per operation, not per id
  const response = http.get(request.url(data), { headers: HEADERS, tags: { name: request.name, ...phaseTag() } });
  check(response, {
    'status is 200': (r) => r.status === 200,
    'body is JSON': (r) => (r.headers['Content-Type'] || '').startsWith('application/json'),
  });
}

/** Tags the request with the phase of the spike (baseline, peak) or the step of the stress test. */
function phaseTag() {
  // From the start of the scenario, not of the run: setup() comes before it
  const elapsedS = (Date.now() - exec.scenario.startTime) / 1000;
  if (MODE === 'stress') {
    const index = Math.min(Math.floor(elapsedS / (STRESS_RAMP_S + STRESS_STEP_S)), STRESS_RATES.length - 1);
    return { step: pad(STRESS_RATES[index]) };
  }
  const peakStart = BASELINE_DURATION_S + STEP_S;
  const peakEnd = peakStart + PEAK_DURATION_S;
  if (elapsedS < BASELINE_DURATION_S) return { phase: 'baseline' };
  if (elapsedS >= peakStart && elapsedS < peakEnd) return { phase: 'peak' };
  return { phase: 'transition' };
}

// ---- helpers -------------------------------------------------------------------------------------------

function getJson(url) {
  const response = http.get(url, { headers: HEADERS, tags: { name: 'setup' } });
  if (response.status === 429) {
    fail('The HTTP edge rate-limited the test: run it through tests/load/run-load.sh, which raises the limits (README, 6.5)');
  }
  if (response.status !== 200) fail(`GET ${url} answered ${response.status} during setup`);
  return response.json();
}

function pick(values) {
  return values[Math.floor(Math.random() * values.length)];
}

function sample(values, size) {
  const step = Math.max(1, Math.floor(values.length / size));
  return values.filter((_, index) => index % step === 0).slice(0, size);
}

/** Zero-padded rate, so the per-step lines of the summary sort in numeric order. */
function pad(rate) {
  return String(rate).padStart(4, '0');
}

function int(name, fallback) {
  const raw = __ENV[name];
  if (raw === undefined || raw === '') return fallback;
  const value = Number.parseInt(raw, 10);
  if (!Number.isInteger(value) || value <= 0) throw new Error(`${name} must be a positive integer, got '${raw}'`);
  return value;
}
