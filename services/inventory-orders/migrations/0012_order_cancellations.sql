-- Persist full order cancellations and their progress (L19, L20, L30).
-- Each order accepts at most one cancellation request.
CREATE TABLE order_cancellations (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    order_id bigint NOT NULL UNIQUE REFERENCES orders (id),
    requested_by text NOT NULL,
    reason text NOT NULL,
    state text NOT NULL DEFAULT 'REQUESTED',
    seats_released boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    correlation_id text NOT NULL,

    CONSTRAINT order_cancellations_reason_not_empty
        CHECK (length(reason) > 0),

    CONSTRAINT order_cancellations_valid_state
        CHECK (
            state IN (
                'REQUESTED',
                'WAITING_PAYMENT_RESOLUTION',
                'REFUND_PENDING',
                'WAITING_TICKET_REVOCATION',
                'COMPLETED',
                'FAILED'
            )
        ),

    CONSTRAINT order_cancellations_valid_timestamps
        CHECK (updated_at >= created_at),

    CONSTRAINT order_cancellations_release_consistency
        CHECK (seats_released = (state = 'COMPLETED'))
);

-- Preserve the original accepted response for idempotent retries (L11).
-- The replay window is independent of the cancellation deadline.
CREATE TABLE cancellation_idempotency (
    caller_id text NOT NULL,
    request_key text NOT NULL,
    cancellation_id bigint NOT NULL REFERENCES order_cancellations (id),
    response jsonb NOT NULL,
    expires_at timestamptz NOT NULL,

    PRIMARY KEY (caller_id, request_key)
);

-- Support periodic removal of expired idempotency records.
CREATE INDEX cancellation_idempotency_expiry_idx
    ON cancellation_idempotency (expires_at);