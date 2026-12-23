ALTER TABLE session_provisioning_outbox
    ADD COLUMN correlation_id TEXT;

-- Existing in-flight tasks cannot recover the original request ID; keep them traceable by their stable outbox ID.
UPDATE session_provisioning_outbox
SET correlation_id = outbox_id
WHERE correlation_id IS NULL;

ALTER TABLE session_provisioning_outbox
    ALTER COLUMN correlation_id SET NOT NULL;
