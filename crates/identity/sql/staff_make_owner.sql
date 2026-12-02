-- Makes the staff member an email names the owner of this business, if they
-- have joined, and says what came of it.
SELECT
    m.outcome,
    m.owner
FROM identity.staff_make_owner($1) AS m;
