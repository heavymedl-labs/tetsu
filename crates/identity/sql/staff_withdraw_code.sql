-- Takes back a code that could not be emailed: true for one taken, null for
-- none.
SELECT identity.staff_withdraw_code($1, $2, $3) AS withdrawn;
