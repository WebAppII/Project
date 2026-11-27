-- V3__published_events_index.sql
-- Supports keyset pagination of GET /events over published events only.
-- Partial, so the seek skips DRAFT and ARCHIVED events instead of filtering them row by row,
-- and the index only grows with the public catalogue.
CREATE INDEX IF NOT EXISTS idx_events_published_by_id
    ON events (event_id)
    WHERE publication_state = 'PUBLISHED';
