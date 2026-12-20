-- Expand the seat projection without rewriting existing rows (L20, L30).
-- The original price remains readable by older service versions.
ALTER TABLE inventory_seats ADD COLUMN price_cents bigint;

-- The inventory projection trigger still supplies price_amount. Keep both
-- representations consistent for writes from either application version.
CREATE FUNCTION sync_inventory_price_cents() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.price_amount !~ '^(0|[1-9][0-9]*)[.][0-9]{2}$' THEN
        RAISE EXCEPTION 'Invalid projected seat price' USING ERRCODE = '23514';
    END IF;
    NEW.price_cents := replace(NEW.price_amount, '.', '')::bigint;
    IF NEW.price_cents > 1844674407370955161 THEN
        RAISE EXCEPTION 'Seat price exceeds the basket limit' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER inventory_seats_sync_price
BEFORE INSERT OR UPDATE OF price_amount, price_cents ON inventory_seats
FOR EACH ROW EXECUTE FUNCTION sync_inventory_price_cents();
