-- Version of the sellable configuration sent to Inventory & Orders.
-- Unlike the optimistic-locking `version`, it advances only when the configuration changes,
-- so re-provisioning an unchanged session after a FAILED attempt is an identical retry.
ALTER TABLE sessions ADD COLUMN configuration_version bigint NOT NULL DEFAULT 1
    CHECK (configuration_version >= 1);
