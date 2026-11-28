-- Saves the set of codes a staff member said they kept.
SELECT identity.staff_save_codes($1, $2, $3::text::uuid) AS saved;
