-- Correlation id of the request that enqueued a provisioning task.
-- The background worker restores it, so the logs of every attempt and the call to
-- Inventory & Orders carry the same id as the publication request.
-- Nullable: rows written before this migration fall back to their outbox id.
ALTER TABLE session_provisioning_outbox
    ADD COLUMN correlation_id TEXT NULL;
