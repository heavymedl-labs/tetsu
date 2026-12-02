SELECT
    n.id,
    n.slug,
    n.name
FROM tenancy.tenants_named($1) AS n;
