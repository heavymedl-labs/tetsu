-- A staff member's recovery codes (ADR-0041, ADR-0097): one set of ten, each
-- stored only as its SHA-256 hash, which 112 bits allows (ADR-0047). A set is
-- made on the codes page and saved once the person says they kept it; making
-- another replaces it whole. Using a code is #113's. Identity's role reaches
-- them only through the functions below, each bound to the session asking,
-- as adding a passkey is.
SET lock_timeout = '5s';
SET statement_timeout = '30s';

CREATE TABLE identity.staff_code_sets (
    staff_id bigint PRIMARY KEY REFERENCES identity.staff (id),
    -- What the page's Continue names, so it saves only the set it showed.
    id uuid NOT NULL UNIQUE DEFAULT uuidv7(),
    made_at timestamptz NOT NULL,
    saved_at timestamptz CHECK (saved_at >= made_at)
);

COMMENT ON TABLE identity.staff_code_sets IS
'tetsu:global: a staff member''s codes recover their one identity (ADR-0041)';

CREATE TABLE identity.staff_recovery_codes (
    code_hash bytea PRIMARY KEY CHECK (octet_length(code_hash) = 32),
    staff_id bigint NOT NULL
    REFERENCES identity.staff_code_sets (staff_id) ON DELETE CASCADE,
    used_at timestamptz
);

COMMENT ON TABLE identity.staff_recovery_codes IS
'tetsu:global: a code is found by its hash before anyone is logged in (#113)';

CREATE INDEX staff_recovery_codes_staff_id
ON identity.staff_recovery_codes (staff_id);

-- The runner's default privileges give Identity's role every right on a new
-- table; it gets none, and the functions below act for it.
REVOKE ALL ON identity.staff_code_sets, identity.staff_recovery_codes
FROM tetsu_identity;
GRANT SELECT, INSERT, UPDATE (saved_at), DELETE ON identity.staff_code_sets
TO tetsu_identity_lookup;
GRANT SELECT, INSERT, DELETE ON identity.staff_recovery_codes
TO tetsu_identity_lookup;

-- A staff member's set: when it was made and saved, and how many of its codes
-- are unused; no row for one who has none. Identity's role may ask for any
-- staff member, learning only counts and times, as it learns their first
-- business (0019).
CREATE FUNCTION identity.staff_codes(wanted_staff bigint)
RETURNS TABLE (made_at timestamptz, saved_at timestamptz, unused bigint)
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT
        c.made_at,
        c.saved_at,
        (
            SELECT count(*) FROM identity.staff_recovery_codes AS r
            WHERE r.staff_id = c.staff_id AND r.used_at IS NULL
        )
    FROM identity.staff_code_sets AS c
    WHERE c.staff_id = wanted_staff
$$;

-- Makes a new set of ten codes from their hashes, replacing any set the staff
-- member had, for the live session `wanted_session` of theirs: one a passkey
-- proved within ten minutes, or, while they have no saved set, one joining
-- began within ten minutes (ADR-0097). Answers the new set's id, and whether
-- it replaced a saved set; no row when the session may not.
CREATE FUNCTION identity.staff_make_codes(
    wanted_session bytea,
    wanted_staff bigint,
    wanted_hashes bytea[]
)
RETURNS TABLE (set_id uuid, replaced boolean)
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    at timestamptz;
    saved boolean;
    made uuid;
BEGIN
    IF cardinality(wanted_hashes) IS DISTINCT FROM 10 THEN
        RETURN;
    END IF;
    -- Two sets made at once for one person wait for each other here, so the
    -- second replaces the first whole.
    PERFORM FROM identity.staff AS o WHERE o.id = wanted_staff
    FOR NO KEY UPDATE;
    at := identity.staff_holding(wanted_staff);
    IF at IS NULL THEN
        RETURN;
    END IF;
    saved := EXISTS (
        SELECT FROM identity.staff_code_sets AS c
        WHERE c.staff_id = wanted_staff AND c.saved_at IS NOT NULL
    );
    PERFORM
    FROM identity.staff_sessions AS s
    WHERE
        s.token_hash = wanted_session
        AND s.staff_id = wanted_staff
        AND at < s.ends_at
        AND at < s.last_seen_at + identity.idle_limit(s.realm)
        AND (
            s.proven_at > at - interval '10 minutes'
            OR (
                s.proven_at IS NULL
                AND NOT saved
                AND s.started_at > at - interval '10 minutes'
            )
        );
    IF NOT FOUND THEN
        RETURN;
    END IF;
    DELETE FROM identity.staff_code_sets AS c WHERE c.staff_id = wanted_staff;
    INSERT INTO identity.staff_code_sets (staff_id, made_at)
    VALUES (wanted_staff, at)
    RETURNING id INTO made;
    INSERT INTO identity.staff_recovery_codes (code_hash, staff_id)
    SELECT h, wanted_staff FROM unnest(wanted_hashes) AS h;
    RETURN QUERY SELECT made, saved;
END
$$;

-- Saves the set `wanted_set`, for the live session `wanted_session` of its
-- staff member, once they say they kept its codes. Answers whether it was
-- saved now: false for a set saved already, replaced, or not theirs.
CREATE FUNCTION identity.staff_save_codes(
    wanted_session bytea,
    wanted_staff bigint,
    wanted_set uuid
)
RETURNS boolean
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    at timestamptz := clock_timestamp();
BEGIN
    UPDATE identity.staff_code_sets AS c
    SET saved_at = at
    WHERE
        c.staff_id = wanted_staff
        AND c.id = wanted_set
        AND c.saved_at IS NULL
        AND EXISTS (
            SELECT FROM identity.staff_sessions AS s
            WHERE
                s.token_hash = wanted_session
                AND s.staff_id = wanted_staff
                AND at < s.ends_at
                AND at < s.last_seen_at + identity.idle_limit(s.realm)
        );
    RETURN FOUND;
END
$$;

GRANT EXECUTE ON FUNCTION identity.staff_codes(bigint) TO tetsu_identity;
GRANT EXECUTE ON FUNCTION identity.staff_make_codes(bytea, bigint, bytea[])
TO tetsu_identity;
GRANT EXECUTE ON FUNCTION identity.staff_save_codes(bytea, bigint, uuid)
TO tetsu_identity;

-- A new owner needs CREATE on the schema at the moment it takes a function,
-- and no longer after.
GRANT CREATE ON SCHEMA identity TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_codes(bigint) OWNER TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_make_codes(bytea, bigint, bytea[])
OWNER TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_save_codes(bytea, bigint, uuid)
OWNER TO tetsu_identity_lookup;
REVOKE CREATE ON SCHEMA identity FROM tetsu_identity_lookup;
