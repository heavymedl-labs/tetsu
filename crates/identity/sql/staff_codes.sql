-- A staff member's recovery codes: when the set was made and saved, and how
-- many are unused; no row for one who has none.
SELECT
    c.made_at,
    c.saved_at,
    c.unused
FROM identity.staff_codes($1) AS c;
