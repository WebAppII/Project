-- Track explicit hold releases without changing the original expiry
-- or the stored idempotent response (L11, L20).
ALTER TABLE holds
    ADD COLUMN released boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT holds_single_terminal_state
        CHECK (NOT (converted AND released));