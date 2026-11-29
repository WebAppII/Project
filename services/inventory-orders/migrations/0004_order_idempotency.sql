-- Stores order request keys for the 24-hour replay window.
CREATE TABLE order_idempotency (
    customer_id text NOT NULL,
    request_key text NOT NULL,
    order_id bigint NOT NULL REFERENCES orders (id),
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (customer_id, request_key)
);

-- Preserves retries for existing orders whose replay window is still open.
INSERT INTO order_idempotency (customer_id, request_key, order_id, expires_at)
SELECT
    customer_id,
    request_key,
    id,
    (response ->> 'createdAt')::timestamptz + interval '24 hours'
FROM orders
WHERE (response ->> 'createdAt')::timestamptz + interval '24 hours' > now();

 -- Request-key uniqueness is now enforced by order_idempotency.
ALTER TABLE orders
    DROP CONSTRAINT orders_customer_id_request_key_key;