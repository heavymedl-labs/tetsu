-- When each staff member was last seen at each business (ADR-0098): the Team
-- page shows it, and a staff member's businesses come last used first, so
-- their own pages name, and login lands on, the one they used last. Reading a
-- role records it, at most once in five minutes, in the business's own
-- transaction under its row security, so it never needs a session to hold a
-- business.
SET lock_timeout = '5s';
SET statement_timeout = '30s';

-- Nullable and without a default, so adding it rewrites nothing; a role never
-- used since this migration has none, and the Team page says "Not seen yet".
ALTER TABLE identity.staff_roles ADD COLUMN last_seen_at timestamptz;

GRANT UPDATE (last_seen_at) ON identity.staff_roles TO tetsu_identity;
GRANT SELECT (role_name, last_seen_at) ON identity.staff_roles
TO tetsu_identity_lookup;

-- A staff member's businesses, each with the role held there, the last used
-- first, then those never used by when they were joined; none for one who
-- holds no role. Identity's role may call it for any staff member, learning
-- only businesses' ids and roles, which it may already read every row of, as
-- staff_first_business (0019) does. That function stays until no running
-- release calls it, so a deploy's old instance keeps working; #170 drops
-- both it and staff_team.
CREATE FUNCTION identity.staff_businesses(wanted_staff bigint)
RETURNS TABLE (tenant_id bigint, role_name text)
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT r.tenant_id, r.role_name
    FROM identity.staff_roles AS r
    WHERE r.staff_id = wanted_staff
    ORDER BY r.last_seen_at DESC NULLS LAST, r.created_at, r.tenant_id
$$;

-- This business's staff, the longest here first, with when each was last seen
-- here. A function's columns change only by replacing it, so this is a new
-- one, and staff_team (0019) stays until no running release calls it, as
-- staff_first_business does.
CREATE FUNCTION identity.staff_team_seen()
RETURNS TABLE (
    staff_id bigint,
    name text,
    email text,
    role_name text,
    joined_at timestamptz,
    last_seen_at timestamptz
)
LANGUAGE sql STABLE SECURITY INVOKER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT
        r.staff_id, n.name, n.email, r.role_name, r.created_at, r.last_seen_at
    FROM identity.staff_roles AS r
    CROSS JOIN LATERAL identity.staff_named(r.staff_id) AS n
    ORDER BY r.created_at, r.staff_id
$$;

GRANT EXECUTE ON FUNCTION identity.staff_businesses(bigint),
identity.staff_team_seen()
TO tetsu_identity;

-- A new owner needs CREATE on the schema at the moment it takes a function,
-- and no longer after, as in 0019.
GRANT CREATE ON SCHEMA identity TO tetsu_identity_lookup;
ALTER FUNCTION identity.staff_businesses(bigint) OWNER TO tetsu_identity_lookup;
REVOKE CREATE ON SCHEMA identity FROM tetsu_identity_lookup;
