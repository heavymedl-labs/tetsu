-- Removes a staff member's address, for a fresh session.
SELECT identity.staff_remove_address($1, $2) AS removed;
