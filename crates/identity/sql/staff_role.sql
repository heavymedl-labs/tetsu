-- The role a staff member holds at this business, if any, recording that they
-- were seen here when the record is over five minutes old (ADR-0098). A role
-- a change has locked is skipped, so reading it never waits on the change.
WITH seen AS (
    UPDATE identity.staff_roles AS r
    SET last_seen_at = now()
    WHERE r.id IN (
        SELECT o.id
        FROM identity.staff_roles AS o
        WHERE
            o.staff_id = $1
            AND (
                o.last_seen_at IS NULL
                OR o.last_seen_at < now() - interval '5 minutes'
            )
        FOR UPDATE SKIP LOCKED
    )
)

SELECT r.role_name
FROM identity.staff_roles AS r
WHERE r.staff_id = $1;
