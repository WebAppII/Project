-- Load-test data for the public reads of Catalogue (L22).
--
-- The demo fixture holds one published event and one DRAFT session: keyset pages, joins and payloads on
-- tables that small say nothing about capacity. This seed gives the catalogue a realistic size:
--   50 venues, each with one seating plan of 100 seats (rows A-J, seats 1-10)
--   2 000 PUBLISHED events, each with 2 READY sessions (4 000 sessions)
--   2 price tiers and a complete seat-to-tier assignment per session (400 000 seat prices)
--
-- Only for an ephemeral stack (tests/load/run-load.sh, the nightly load-test job of the CI workflow): it writes READY
-- sessions straight into the Catalogue schema, without provisioning them in Inventory & Orders, so it must
-- never run against a database that serves real traffic. Every INSERT skips existing rows, so a rerun is a no-op.

BEGIN;

INSERT INTO venues (venue_id, organiser_id, name, address, time_zone, version)
SELECT format('ven_load_%s', lpad(v::text, 3, '0')),
       'usr_org_load',
       format('Load Test Arena %s', v),
       format('Via del Carico %s, 10100 Torino TO, Italy', v),
       'Europe/Rome',
       1
FROM generate_series(1, 50) AS v
ON CONFLICT DO NOTHING;

INSERT INTO seating_plans (plan_id, venue_id, version, name)
SELECT format('plan_load_%s', lpad(v::text, 3, '0')),
       format('ven_load_%s', lpad(v::text, 3, '0')),
       1,
       'Main hall'
FROM generate_series(1, 50) AS v
ON CONFLICT DO NOTHING;

INSERT INTO plan_seats (plan_id, seat_id, sector, row, number)
SELECT format('plan_load_%s', lpad(v::text, 3, '0')),
       format('seat_%s%s', chr(64 + r), n),
       'Platea',
       chr(64 + r),
       n::text
FROM generate_series(1, 50) AS v,
     generate_series(1, 10) AS r,
     generate_series(1, 10) AS n
ON CONFLICT DO NOTHING;

INSERT INTO events (event_id, organiser_id, title, description, publication_state, version)
SELECT format('evt_load_%s', lpad(e::text, 4, '0')),
       'usr_org_load',
       format('Load Test Concert %s', e),
       'A synthetic event created by the Catalogue load test.',
       'PUBLISHED',
       1
FROM generate_series(1, 2000) AS e
ON CONFLICT DO NOTHING;

-- Two evening sessions per event, one day apart, in the venue of the event (round robin over the venues).
-- starts_local is derived from starts_at in the venue zone, so the pair stays consistent across DST changes.
INSERT INTO sessions (session_id, event_id, organiser_id, venue_id, plan_id, starts_at, ends_at,
                      sales_open_at, sales_close_at, time_zone, starts_local, state, version)
SELECT format('ses_load_%s_%s', lpad(e::text, 4, '0'), s),
       format('evt_load_%s', lpad(e::text, 4, '0')),
       'usr_org_load',
       format('ven_load_%s', lpad((((e - 1) % 50) + 1)::text, 3, '0')),
       format('plan_load_%s', lpad((((e - 1) % 50) + 1)::text, 3, '0')),
       starts_at,
       starts_at + interval '2 hours',
       starts_at - interval '60 days',
       starts_at - interval '1 hour',
       'Europe/Rome',
       to_char(starts_at AT TIME ZONE 'Europe/Rome', 'YYYY-MM-DD"T"HH24:MI:SS'),
       'READY',
       1
FROM generate_series(1, 2000) AS e,
     generate_series(1, 2) AS s,
     LATERAL (SELECT timestamptz '2027-09-01 19:00:00+00' + make_interval(days => e + s - 1) AS starts_at) AS t
ON CONFLICT DO NOTHING;

INSERT INTO session_price_tiers (session_id, price_tier_id, name, amount, currency)
SELECT format('ses_load_%s_%s', lpad(e::text, 4, '0'), s), tier.id, tier.name, tier.amount, 'EUR'
FROM generate_series(1, 2000) AS e,
     generate_series(1, 2) AS s,
     (VALUES ('tier_front', 'Front rows', '75.00'), ('tier_standard', 'Standard', '45.00')) AS tier (id, name, amount)
ON CONFLICT DO NOTHING;

-- Rows A-C are front rows, the others standard: every seat of the plan has a tier
INSERT INTO session_seat_prices (session_id, plan_id, seat_id, price_tier_id)
SELECT format('ses_load_%s_%s', lpad(e::text, 4, '0'), s),
       format('plan_load_%s', lpad((((e - 1) % 50) + 1)::text, 3, '0')),
       format('seat_%s%s', chr(64 + r), n),
       CASE WHEN r <= 3 THEN 'tier_front' ELSE 'tier_standard' END
FROM generate_series(1, 2000) AS e,
     generate_series(1, 2) AS s,
     generate_series(1, 10) AS r,
     generate_series(1, 10) AS n
ON CONFLICT DO NOTHING;

COMMIT;

-- Fresh statistics, so the planner sees the real table sizes during the run (L18)
ANALYZE venues, seating_plans, plan_seats, events, sessions, session_price_tiers, session_seat_prices;
