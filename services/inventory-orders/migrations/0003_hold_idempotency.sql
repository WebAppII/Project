-- Stores hold request keys for 24 hours independently of seat reservation expiry.
-- The original requested seats and response are stored on the referenced hold.
CREATE TABLE hold_idempotency (
    session_id text NOT NULL,
    customer_id text NOT NULL,
    request_key text NOT NULL,
    hold_id bigint NOT NULL,
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (session_id, customer_id, request_key),
    FOREIGN KEY (session_id, hold_id) REFERENCES holds (session_id, id)
);

-- Preserves retries for existing holds whose 24-hour window is still open.
INSERT INTO hold_idempotency (
    session_id, customer_id, request_key, hold_id, expires_at
)
SELECT
    session_id,
    customer_id,
    request_key,
    id,
    (response ->> 'createdAt')::timestamptz + interval '24 hours'
FROM holds
WHERE (response ->> 'createdAt')::timestamptz + interval '24 hours' > now();

-- Request-key uniqueness is now enforced by hold_idempotency.
-- A new hold can reuse a key after its 24-hour window expires.
ALTER TABLE holds
    DROP CONSTRAINT holds_session_id_customer_id_request_key_key;