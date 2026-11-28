-- Stores the seat configuration sent by Catalogue for each session.
CREATE TABLE inventory (
    session_id text PRIMARY KEY,
    configuration jsonb NOT NULL
);

-- Stores temporary seat reservations and their original responses.
-- The unique key lets Inventory find an earlier hold when the customer retries.
CREATE TABLE holds (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id text NOT NULL REFERENCES inventory,
    customer_id text NOT NULL,
    request_key text NOT NULL,
    expires_at timestamptz NOT NULL,
    seat_ids text[] NOT NULL,
    response jsonb NOT NULL DEFAULT '{}',
    UNIQUE (session_id, customer_id, request_key)
);

-- Supports lookups by session and hold expiry.
CREATE INDEX holds_session_expiry ON holds (session_id, expires_at);
