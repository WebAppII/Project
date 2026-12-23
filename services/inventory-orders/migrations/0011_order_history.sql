-- Index the timestamp exposed by the order snapshot, including legacy rows (L18, L20).
ALTER TABLE orders ADD COLUMN created_at timestamptz;

UPDATE orders SET created_at = (response ->> 'createdAt')::timestamptz
WHERE response ? 'createdAt';

-- Existing writers insert a placeholder and save the snapshot in the same transaction.
CREATE FUNCTION project_order_created_at() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    NEW.created_at := (NEW.response ->> 'createdAt')::timestamptz;
    RETURN NEW;
END;
$$;

CREATE TRIGGER orders_project_created_at
BEFORE INSERT OR UPDATE OF response ON orders
FOR EACH ROW EXECUTE FUNCTION project_order_created_at();

CREATE INDEX orders_customer_page_idx
    ON orders (customer_id, created_at DESC, id DESC)
    WHERE created_at IS NOT NULL;
