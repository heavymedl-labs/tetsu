-- This business's staff, the longest here first, with when each was last seen.
SELECT
    t.staff_id,
    t.name,
    t.email,
    t.role_name,
    t.joined_at,
    t.last_seen_at
FROM identity.staff_team_seen() AS t;
