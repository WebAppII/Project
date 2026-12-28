-- Tracks whether a hold has been converted into an order.
ALTER TABLE holds ADD COLUMN converted boolean NOT NULL DEFAULT false;

-- Allows seat claims to reference a hold in the same session.
ALTER TABLE holds ADD CONSTRAINT holds_session_id_id_unique UNIQUE (session_id, id);

-- Stores at most one claim per seat and session.
-- A NULL expiry keeps the seat reserved for an order after the original hold expires.
CREATE TABLE seat_claims (
    session_id text NOT NULL,
    seat_id text NOT NULL,
    hold_id bigint NOT NULL,
    expires_at timestamptz,
    PRIMARY KEY (session_id, seat_id),
    FOREIGN KEY (session_id, hold_id) REFERENCES holds (session_id, id)
);

-- Backfills claims for holds that are still active from the previous migration.
INSERT INTO seat_claims (session_id, seat_id, hold_id, expires_at)
SELECT session_id, unnest(seat_ids), id, expires_at
FROM holds WHERE expires_at > now();

-- Stores at most one order per hold.
-- The customer and request key identify the original order on retry.
CREATE TABLE orders (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    hold_id bigint NOT NULL UNIQUE REFERENCES holds,
    customer_id text NOT NULL,
    request_key text NOT NULL,
    response jsonb NOT NULL DEFAULT '{}',
    UNIQUE (customer_id, request_key)
);

-- Records one payment initiation task per order.
CREATE TABLE start_payment_tasks (
    order_id bigint PRIMARY KEY REFERENCES orders,
    created_at timestamptz NOT NULL DEFAULT now()
);