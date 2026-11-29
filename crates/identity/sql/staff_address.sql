-- A staff member's notification address, and the one a code is out for to
-- this session.
SELECT
    a.email,
    a.pending
FROM identity.staff_address($1, $2) AS a;
