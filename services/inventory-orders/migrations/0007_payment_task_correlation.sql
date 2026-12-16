-- Expand without rewriting existing tasks or breaking older writers (L20, slide 18).
-- NULL means the originating request ID was never recorded.
ALTER TABLE start_payment_tasks ADD COLUMN correlation_id text;
