-- A staff member's businesses and roles, the last used first.
SELECT
    b.tenant_id,
    b.role_name
FROM identity.staff_businesses($1) AS b;
