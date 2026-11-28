-- Makes a staff member's new set of codes, for a session that may.
SELECT
    m.set_id::text AS set_id,
    m.replaced
FROM identity.staff_make_codes($1, $2, $3) AS m;
