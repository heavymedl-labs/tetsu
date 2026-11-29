-- Everyone to tell about a staff member's event (ADR-0099), each with what the
-- recipient adds to the notice's key, none for the account's email, which keeps
-- the key a single notice always had; and when it was, in words, so the notice
-- needs no clock of its own.
SELECT
    r.email,
    CASE r.recipient
        WHEN 'account' THEN '' ELSE ':' || r.recipient
    END AS suffix,
    to_char(
        $2::timestamptz AT TIME ZONE 'UTC',
        'FMMonth FMDD, YYYY, HH24:MI "UTC"'
    ) AS occurred
FROM identity.staff_recipients($1, $2) AS r;
