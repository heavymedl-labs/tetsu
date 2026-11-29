-- Asks for a code to confirm an address, for a fresh session.
SELECT
    a.outcome,
    a.wait
FROM identity.staff_begin_address($1, $2, $3, $4) AS a;
