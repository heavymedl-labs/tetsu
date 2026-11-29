-- A staff member's notification address (ADR-0041, ADR-0099): a second email,
-- other than their account's, that notices reach too. It counts once a code
-- emailed to it is typed by the session that asked, which must have proved a
-- passkey within ten minutes to ask. Identity's role reaches it only through
-- the functions below: the page's, each bound to the session asking, as
-- recovery codes are, and the notices', which read it by staff member, as
-- staff_email (0018) does.
SET lock_timeout = '5s';
SET statement_timeout = '30s';

-- Nullable and without a default, so adding it rewrites nothing; its check
-- reads the table once, which holds a row per staff member.
ALTER TABLE identity.staff
ADD COLUMN notification_email text CHECK (
    octet_length(notification_email) BETWEEN 3 AND 254
    AND notification_email !~ '[[:cntrl:][:space:]"<>]'
);

-- The code a staff member asked for, one at a time, under its SHA-256 hash,
-- for the session that asked, with the wrong tries it has had; and when each
-- of the last five codes went, which outlive any one code so a new request
-- cannot reset them, and count codes in the hour before each request.
CREATE TABLE identity.staff_address_codes (
    staff_id bigint PRIMARY KEY REFERENCES identity.staff (id),
    session_hash bytea CHECK (octet_length(session_hash) = 32),
    -- A plain address, as staff.email is (0013).
    email text CHECK (
        octet_length(email) BETWEEN 3 AND 254
        AND email !~ '[[:cntrl:][:space:]"<>]'
    ),
    code_hash bytea CHECK (octet_length(code_hash) = 32),
    ends_at timestamptz,
    tries bigint NOT NULL DEFAULT 0 CHECK (tries BETWEEN 0 AND 5),
    sent_at timestamptz[] NOT NULL DEFAULT '{}' CHECK (
        cardinality(sent_at) <= 5
    )
);

COMMENT ON TABLE identity.staff_address_codes IS
'tetsu:global: a staff member''s one identity sets its address (ADR-0099)';

-- The addresses a change reached, at the time of the change: the one it
-- confirmed and the one it retired, so the notice of that change goes to them
-- as they were then, whenever it is delivered. The notice finds them by its
-- event's time, which is the same transaction's, since an event never carries
-- an address. They stay while a notice may still be retried, which a kept event
-- is without end; how long beyond that is #22's.
CREATE TABLE identity.staff_address_changes (
    staff_id bigint NOT NULL REFERENCES identity.staff (id),
    changed_at timestamptz NOT NULL,
    recipient text NOT NULL CHECK (recipient IN ('notify', 'retired')),
    email text NOT NULL CHECK (
        octet_length(email) BETWEEN 3 AND 254
        AND email !~ '[[:cntrl:][:space:]"<>]'
    ),
    PRIMARY KEY (staff_id, changed_at, recipient)
);

COMMENT ON TABLE identity.staff_address_changes IS
'tetsu:global: the notice of a change reaches the addresses it changed';

-- The runner's default privileges give Identity's role every right on a new
-- table; it gets none, and the functions below act for it.
REVOKE ALL ON identity.staff_address_codes, identity.staff_address_changes
FROM tetsu_identity;
GRANT SELECT, INSERT, UPDATE, DELETE ON identity.staff_address_codes
TO tetsu_identity_lookup;
GRANT SELECT, INSERT ON identity.staff_address_changes
TO tetsu_identity_lookup;
GRANT SELECT (id, email, notification_email), UPDATE (notification_email)
ON identity.staff TO tetsu_identity_lookup;

-- Whether `wanted_session` is a live session of `wanted_staff` by `at`, and,
-- when `fresh`, one a passkey proved within ten minutes.
CREATE FUNCTION identity.staff_live(
    wanted_session bytea, wanted_staff bigint, at timestamptz, fresh boolean
)
RETURNS boolean
LANGUAGE sql STABLE
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT EXISTS (
        SELECT FROM identity.staff_sessions AS s
        WHERE
            s.token_hash = wanted_session
            AND s.staff_id = wanted_staff
            AND at < s.ends_at
            AND at < s.last_seen_at + identity.idle_limit(s.realm)
            AND (NOT fresh OR s.proven_at > at - interval '10 minutes')
    )
$$;

-- Keeps the addresses a change reaches at the transaction's time, which its
-- event's is: `confirmed`, if any, and `retired`, if any.
CREATE FUNCTION identity.staff_record_change(
    wanted_staff bigint, confirmed text, retired text
)
RETURNS void
LANGUAGE sql VOLATILE
SET search_path = pg_catalog, pg_temp
AS $$
    INSERT INTO identity.staff_address_changes (
        staff_id, changed_at, recipient, email
    )
    SELECT wanted_staff, now(), r.recipient, r.email
    FROM (VALUES ('notify', confirmed), ('retired', retired)) AS r (recipient, email)
    WHERE r.email IS NOT NULL;
$$;

-- The confirmed address of the staff member a live session names, if any,
-- and the address a code is out for, if that session asked for it and it is
-- still good; no row for a session that is not theirs or not live.
CREATE FUNCTION identity.staff_address(
    wanted_session bytea, wanted_staff bigint
)
RETURNS TABLE (email text, pending text)
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT
        o.notification_email,
        (
            SELECT c.email FROM identity.staff_address_codes AS c
            WHERE
                c.staff_id = o.id
                AND c.session_hash = wanted_session
                AND c.code_hash IS NOT NULL
                AND c.ends_at > clock_timestamp()
        )
    FROM identity.staff AS o
    WHERE
        o.id = wanted_staff
        AND identity.staff_live(
            wanted_session, wanted_staff, clock_timestamp(), FALSE
        )
$$;

-- Starts confirming `wanted_email` for a fresh session of `wanted_staff`,
-- under the hash of the code emailed to it, replacing any code out. Answers
-- `sent`; `stale` for a session that may not; `same` for the account's own
-- email or the address already confirmed, ignoring case; or `limited` with
-- the seconds to wait once five codes went out in the hour before.
CREATE FUNCTION identity.staff_begin_address(
    wanted_session bytea,
    wanted_staff bigint,
    wanted_email text,
    wanted_hash bytea
)
RETURNS TABLE (outcome text, wait bigint)
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    at timestamptz;
    recent timestamptz[];
BEGIN
    -- Two requests at once for one person wait for each other here, and the
    -- clock is read after the wait, refusing a disabled staff member.
    PERFORM FROM identity.staff AS o WHERE o.id = wanted_staff
    FOR NO KEY UPDATE;
    at := identity.staff_holding(wanted_staff);
    IF
        at IS NULL
        OR NOT identity.staff_live(wanted_session, wanted_staff, at, TRUE)
    THEN
        RETURN QUERY SELECT 'stale'::text, NULL::bigint;
        RETURN;
    END IF;
    IF EXISTS (
        SELECT FROM identity.staff AS o
        WHERE
            o.id = wanted_staff
            AND (
                lower(o.email) = lower(wanted_email)
                OR lower(o.notification_email) = lower(wanted_email)
            )
    ) THEN
        RETURN QUERY SELECT 'same'::text, NULL::bigint;
        RETURN;
    END IF;
    INSERT INTO identity.staff_address_codes AS c (staff_id)
    VALUES (wanted_staff)
    ON CONFLICT (staff_id) DO NOTHING;
    -- The codes that went in the hour before this request, oldest first.
    SELECT coalesce(array_agg(t ORDER BY t), '{}') INTO recent
    FROM identity.staff_address_codes AS c
    CROSS JOIN LATERAL unnest(c.sent_at) AS t
    WHERE c.staff_id = wanted_staff AND t > at - interval '1 hour';
    IF cardinality(recent) >= 5 THEN
        RETURN QUERY SELECT
            'limited'::text,
            ceil(extract(EPOCH FROM recent[1] + interval '1 hour' - at))::bigint;
        RETURN;
    END IF;
    UPDATE identity.staff_address_codes AS c
    SET
        session_hash = wanted_session,
        email = wanted_email,
        code_hash = wanted_hash,
        ends_at = at + interval '10 minutes',
        tries = 0,
        sent_at = recent || at
    WHERE c.staff_id = wanted_staff;
    RETURN QUERY SELECT 'sent'::text, NULL::bigint;
END
$$;

-- Confirms the address a code is out for, if `wanted_hash` is its code's hash
-- and `wanted_session` the live session that asked, within ten minutes and
-- five tries. Answers `confirmed`, keeping the address it confirms and any
-- it retires at the transaction's time, which the notice reads; `wrong`,
-- counting a try and spending the code at the fifth; or `spent` for no code
-- good for this session.
CREATE FUNCTION identity.staff_confirm_address(
    wanted_session bytea,
    wanted_staff bigint,
    wanted_hash bytea
)
RETURNS TABLE (outcome text, replaced boolean)
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    at timestamptz;
    kept identity.staff_address_codes;
    old text;
BEGIN
    PERFORM FROM identity.staff AS o WHERE o.id = wanted_staff
    FOR NO KEY UPDATE;
    -- The clock, read after the wait, and none for a disabled staff member,
    -- whose code then matches nothing.
    at := identity.staff_holding(wanted_staff);
    SELECT c.* INTO kept FROM identity.staff_address_codes AS c
    WHERE
        c.staff_id = wanted_staff
        AND c.session_hash = wanted_session
        AND c.code_hash IS NOT NULL
        AND c.ends_at > at
        AND identity.staff_live(wanted_session, wanted_staff, at, FALSE);
    IF NOT FOUND THEN
        RETURN QUERY SELECT 'spent'::text, FALSE;
        RETURN;
    END IF;
    IF kept.code_hash IS DISTINCT FROM wanted_hash THEN
        UPDATE identity.staff_address_codes AS c
        SET
            tries = c.tries + 1,
            code_hash = CASE WHEN c.tries + 1 >= 5 THEN NULL ELSE c.code_hash END
        WHERE c.staff_id = wanted_staff;
        RETURN QUERY SELECT 'wrong'::text, FALSE;
        RETURN;
    END IF;
    SELECT o.notification_email INTO old FROM identity.staff AS o
    WHERE o.id = wanted_staff;
    PERFORM identity.staff_record_change(wanted_staff, kept.email, old);
    UPDATE identity.staff AS o
    SET notification_email = kept.email
    WHERE o.id = wanted_staff;
    UPDATE identity.staff_address_codes AS c
    SET session_hash = NULL, email = NULL, code_hash = NULL, ends_at = NULL, tries = 0
    WHERE c.staff_id = wanted_staff;
    RETURN QUERY SELECT 'confirmed'::text, old IS NOT NULL;
END
$$;

-- Removes a staff member's address for a fresh session of theirs, keeping it
-- at the transaction's time, which the notice reads. Answers `removed`;
-- `stale` for a session that may not; or `none` for no address to remove.
CREATE FUNCTION identity.staff_remove_address(
    wanted_session bytea,
    wanted_staff bigint
)
RETURNS text
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    at timestamptz;
    old text;
BEGIN
    SELECT o.notification_email INTO old FROM identity.staff AS o
    WHERE o.id = wanted_staff
    FOR NO KEY UPDATE;
    -- The clock, read after the wait, and none for a disabled staff member.
    at := identity.staff_holding(wanted_staff);
    IF
        at IS NULL
        OR NOT identity.staff_live(wanted_session, wanted_staff, at, TRUE)
    THEN
        RETURN 'stale';
    END IF;
    IF old IS NULL THEN
        RETURN 'none';
    END IF;
    PERFORM identity.staff_record_change(wanted_staff, NULL, old);
    UPDATE identity.staff AS o
    SET notification_email = NULL
    WHERE o.id = wanted_staff;
    RETURN 'removed';
END
$$;

-- Takes back the code under `wanted_hash` that the session asking was given
-- but that could not be emailed, so the page offers no field for it. It still
-- counts against the hour, since a send whose outcome is unknown may have
-- arrived, and so asking again is limited however the mail answers. Answers
-- true for a code taken, and null for none.
CREATE FUNCTION identity.staff_withdraw_code(
    wanted_session bytea,
    wanted_staff bigint,
    wanted_hash bytea
)
RETURNS boolean
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    UPDATE identity.staff_address_codes AS c
    SET
        session_hash = NULL,
        email = NULL,
        code_hash = NULL,
        ends_at = NULL,
        tries = 0
    WHERE
        c.staff_id = wanted_staff
        AND c.session_hash = wanted_session
        AND c.code_hash = wanted_hash
    RETURNING TRUE;
$$;

-- Everyone a notice of a staff member's event at `at` goes to, each as the
-- recipient that keys its notice: their account's email; for a change of
-- address, the address it confirmed and the one it retired, as they were then;
-- and for any other event, their confirmed address. Identity's role may ask
-- for any staff member, as for staff_email (0018).
CREATE FUNCTION identity.staff_recipients(wanted_staff bigint, at timestamptz)
RETURNS TABLE (recipient text, email text)
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT 'account', o.email FROM identity.staff AS o WHERE o.id = wanted_staff
    UNION ALL
    SELECT c.recipient, c.email FROM identity.staff_address_changes AS c
    WHERE c.staff_id = wanted_staff AND c.changed_at = at
    UNION ALL
    SELECT 'notify', o.notification_email FROM identity.staff AS o
    WHERE
        o.id = wanted_staff
        AND o.notification_email IS NOT NULL
        AND NOT EXISTS (
            SELECT FROM identity.staff_address_changes AS c
            WHERE c.staff_id = wanted_staff AND c.changed_at = at
        )
$$;

-- The helper runs as whoever calls it, which is the functions below' owner.
REVOKE EXECUTE ON FUNCTION
identity.staff_live(bytea, bigint, timestamptz, boolean),
identity.staff_record_change(bigint, text, text)
FROM public;
GRANT EXECUTE ON FUNCTION
identity.staff_live(bytea, bigint, timestamptz, boolean),
identity.staff_record_change(bigint, text, text)
TO tetsu_identity_lookup;
GRANT EXECUTE ON FUNCTION identity.staff_address(bytea, bigint),
identity.staff_begin_address(bytea, bigint, text, bytea),
identity.staff_confirm_address(bytea, bigint, bytea),
identity.staff_remove_address(bytea, bigint),
identity.staff_withdraw_code(bytea, bigint, bytea),
identity.staff_recipients(bigint, timestamptz)
TO tetsu_identity;

-- A new owner needs CREATE on the schema at the moment it takes a function,
-- and no longer after.
GRANT CREATE ON SCHEMA identity TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_address(bytea, bigint)
OWNER TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_begin_address(bytea, bigint, text, bytea)
OWNER TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_confirm_address(bytea, bigint, bytea)
OWNER TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_remove_address(bytea, bigint)
OWNER TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_withdraw_code(bytea, bigint, bytea)
OWNER TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_recipients(bigint, timestamptz)
OWNER TO tetsu_identity_lookup;
REVOKE CREATE ON SCHEMA identity FROM tetsu_identity_lookup;
