-- The ids, slugs, and names of several tenants at once, for a staff member's
-- list of the businesses they work at (ADR-0100), in one call rather than two
-- a business. Ids no tenant has find nothing. Counting up the ids lists every
-- slug and name, which each business's own page already shows (ADR-0042).
SET lock_timeout = '5s';
SET statement_timeout = '30s';

CREATE FUNCTION tenants_named(wanted bigint[])
RETURNS TABLE (id bigint, slug text, name text)
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT t.id, t.slug, t.name
    FROM tenancy.tenants AS t
    WHERE t.id = ANY(wanted)
$$;

REVOKE EXECUTE ON FUNCTION tenants_named(bigint[]) FROM public;
GRANT EXECUTE ON FUNCTION tenants_named(bigint[]) TO tetsu_tenancy;

GRANT CREATE ON SCHEMA tenancy TO tetsu_tenancy_lookup;
ALTER FUNCTION tenants_named(bigint[]) OWNER TO tetsu_tenancy_lookup;
REVOKE CREATE ON SCHEMA tenancy FROM tetsu_tenancy_lookup;
