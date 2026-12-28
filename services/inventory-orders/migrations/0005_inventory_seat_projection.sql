-- Index seat-map rows in the same order used by cursor pagination (L18).
CREATE TABLE inventory_seats (
    session_id text NOT NULL REFERENCES inventory(session_id) ON DELETE CASCADE,
    seat_id text COLLATE "C" NOT NULL,
    sector text COLLATE "C" NOT NULL,
    row_label text COLLATE "C" NOT NULL,
    seat_number text COLLATE "C" NOT NULL,
    price_amount text NOT NULL,
    PRIMARY KEY (session_id, seat_id)
);

CREATE INDEX inventory_seats_page_idx
    ON inventory_seats (session_id, sector, row_label, seat_number, seat_id);

-- Populate the projection in the same transaction as inventory provisioning.
CREATE FUNCTION project_inventory_seats() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO inventory_seats (
        session_id, seat_id, sector, row_label, seat_number, price_amount
    )
    SELECT NEW.session_id, seat ->> 'seatId', seat ->> 'sector',
           seat ->> 'row', seat ->> 'number', seat -> 'unitPrice' ->> 'amount'
    FROM jsonb_array_elements(NEW.configuration -> 'seats') AS seats(seat);

    RETURN NEW;
END;
$$;

CREATE TRIGGER inventory_seats_after_insert
AFTER INSERT ON inventory
FOR EACH ROW EXECUTE FUNCTION project_inventory_seats();

-- Backfill inventories already provisioned before this migration.
INSERT INTO inventory_seats (
    session_id, seat_id, sector, row_label, seat_number, price_amount
)
SELECT i.session_id, seat ->> 'seatId', seat ->> 'sector',
       seat ->> 'row', seat ->> 'number', seat -> 'unitPrice' ->> 'amount'
FROM inventory AS i
CROSS JOIN LATERAL jsonb_array_elements(i.configuration -> 'seats') AS seats(seat);