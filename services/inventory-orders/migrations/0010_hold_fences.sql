-- Hold IDs are allocated after the ordered seat locks, never before (L19, L29).
-- Keep the highest accepted token even after a release deletes the claim.
CREATE TABLE seat_fences (
    session_id text NOT NULL,
    seat_id text NOT NULL,
    token bigint NOT NULL,
    PRIMARY KEY (session_id, seat_id),
    FOREIGN KEY (session_id, seat_id) REFERENCES inventory_seats ON DELETE CASCADE
);

INSERT INTO seat_fences SELECT session_id, seat_id, hold_id FROM seat_claims;

CREATE FUNCTION guard_seat_fence() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        INSERT INTO seat_fences AS f VALUES (NEW.session_id, NEW.seat_id, NEW.hold_id)
        ON CONFLICT (session_id, seat_id) DO UPDATE SET token = EXCLUDED.token
        WHERE f.token < EXCLUDED.token;
        IF NOT FOUND THEN
            RAISE EXCEPTION 'Stale seat token' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
    IF NOT EXISTS (SELECT FROM seat_fences WHERE session_id=OLD.session_id
        AND seat_id=OLD.seat_id AND token=OLD.hold_id) THEN
        RAISE EXCEPTION 'Stale seat owner' USING ERRCODE = '23514';
    END IF;
    IF TG_OP = 'DELETE' THEN RETURN OLD; END IF;
    IF (NEW.session_id, NEW.seat_id, NEW.hold_id) IS DISTINCT FROM
       (OLD.session_id, OLD.seat_id, OLD.hold_id) THEN
        RAISE EXCEPTION 'Claim owner cannot change in place' USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER seat_fence_guard BEFORE INSERT OR UPDATE OR DELETE ON seat_claims
FOR EACH ROW EXECUTE FUNCTION guard_seat_fence();

-- A committed change remains eligible for delivery after process failure (L28).
CREATE TABLE hold_sync (
    hold_id bigint PRIMARY KEY REFERENCES holds ON DELETE CASCADE,
    due_at timestamptz NOT NULL DEFAULT now(),
    revision bigint NOT NULL DEFAULT 1
);
CREATE INDEX hold_sync_due ON hold_sync(due_at, hold_id);
INSERT INTO hold_sync(hold_id)
SELECT id FROM holds WHERE NOT converted AND NOT released AND expires_at > now();

CREATE FUNCTION enqueue_hold_sync() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO hold_sync(hold_id) VALUES (NEW.id)
    ON CONFLICT (hold_id) DO UPDATE SET due_at=now(), revision=hold_sync.revision+1;
    RETURN NEW;
END;
$$;
CREATE TRIGGER hold_sync_change AFTER INSERT OR UPDATE OF converted, released, expires_at ON holds
FOR EACH ROW EXECUTE FUNCTION enqueue_hold_sync();
