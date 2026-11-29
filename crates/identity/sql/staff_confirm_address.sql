-- Confirms the address a code is out for, for the session that asked.
SELECT
    c.outcome,
    c.replaced
FROM identity.staff_confirm_address($1, $2, $3) AS c;
