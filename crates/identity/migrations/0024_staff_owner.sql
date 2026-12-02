-- Making a staff member who has joined the owner of a business, for seeding a
-- demo business with its owner and, later, business signup (ADR-0100). No
-- staff member is ever made here: one with no passkey, or none at all, is
-- reported, and the staff command invites them. A business that has an owner
-- gains none, so seeding never undoes a removal.
SET lock_timeout = '5s';
SET statement_timeout = '30s';

-- The staff member an email names, whatever its case: their id, whether they
-- are disabled, and whether they have joined, by holding a passkey; nothing
-- for an email no staff member has. Their row is held in share mode until the
-- transaction ends, so a disable waits for the role this decides on. A
-- definer, since Identity's role reads no staff row of its own.
CREATE FUNCTION identity.staff_by_email(
    wanted_email text,
    OUT who bigint,
    OUT disabled boolean,
    OUT joined boolean
)
LANGUAGE plpgsql VOLATILE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM identity.require_read_committed('making an owner');
    SELECT
        o.id,
        o.disabled_at IS NOT NULL,
        EXISTS (
            SELECT FROM identity.staff_passkeys AS p WHERE p.staff_id = o.id
        )
    INTO who, disabled, joined
    FROM identity.staff AS o
    WHERE lower(o.email) = lower(wanted_email)
    FOR SHARE OF o;
END
$$;

-- Makes the staff member an email names the owner of this business, if it has
-- none, and says what came of it: owner, given now; held, for one who holds a
-- role here already, which is left as it is; owned, for a business that has an
-- owner already, so a removal its owner made stands; disabled; or unjoined,
-- for an email no staff member with a passkey has. Only owner writes
-- anything. Run as Identity's role in the business's own transaction, so row
-- security keeps every read and write to this business. Grants at one
-- business wait for each other on a lock of its own, held until the
-- transaction ends, so two at once never give it two owners.
CREATE FUNCTION identity.staff_make_owner(
    wanted_email text,
    OUT outcome text,
    OUT owner bigint
)
LANGUAGE plpgsql VOLATILE SECURITY INVOKER
SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    disabled boolean;
    joined boolean;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended(
        'identity.staff_make_owner:'
        || current_setting('app.tenant_id', TRUE),
        0
    ));
    SELECT s.who, s.disabled, s.joined
    INTO owner, disabled, joined
    FROM identity.staff_by_email(wanted_email) AS s;
    outcome := CASE
        WHEN disabled THEN 'disabled'
        WHEN joined IS NOT TRUE THEN 'unjoined'
    END;
    IF outcome IS NOT NULL THEN
        RETURN;
    END IF;
    IF EXISTS (
        SELECT FROM identity.staff_roles AS r WHERE r.staff_id = owner
    ) THEN
        outcome := 'held';
        RETURN;
    ELSIF EXISTS (
        SELECT FROM identity.staff_roles AS r WHERE r.role_name = 'owner'
    ) THEN
        outcome := 'owned';
        RETURN;
    END IF;
    INSERT INTO identity.staff_roles (tenant_id, staff_id, role_name)
    VALUES (
        (SELECT nullif(current_setting('app.tenant_id', TRUE), '')::bigint),
        owner,
        'owner'
    )
    ON CONFLICT (tenant_id, staff_id) DO NOTHING;
    outcome := CASE WHEN FOUND THEN 'owner' ELSE 'held' END;
END
$$;

REVOKE EXECUTE ON FUNCTION identity.staff_by_email(text),
identity.staff_make_owner(text)
FROM public;
GRANT EXECUTE ON FUNCTION identity.staff_by_email(text),
identity.staff_make_owner(text)
TO tetsu_identity;

-- A new owner needs CREATE on the schema at the moment it takes a function,
-- and no longer after.
GRANT CREATE ON SCHEMA identity TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_by_email(text) OWNER TO tetsu_identity_lookup;
REVOKE CREATE ON SCHEMA identity FROM tetsu_identity_lookup;
