-- Read the inventory version without loading the seat configuration (L18).
ALTER TABLE inventory
    ADD COLUMN configuration_version bigint
    GENERATED ALWAYS AS ((configuration ->> 'configurationVersion')::bigint) STORED NOT NULL;