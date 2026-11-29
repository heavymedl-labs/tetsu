# 0098. Switching business by link

- Status: Accepted
- Date: 2026-11-28
- Amends [ADR-0040](0040-identity-and-sign-in.md): a staff session holds no business, so switching business
  issues no new session token

## Context

[#111](https://github.com/heavymedl-labs/tetsu/issues/111)'s sub-slice 6 lets a staff member who works at several
businesses move between them, and shows "last seen" on the Team page.
[ADR-0096](0096-staff-permissions-and-the-team-page.md) left two things to it: how a session records its business,
and "last seen", which waited on that.

ADR-0040 says a session records "the staff role in use" and a new token is issued on a switch (`v5.0.0-7.2.4`). Since
then, ADR-0096 put the business in every staff address and reads the role on every request, rejecting Stripe's
business in the session. A staff session now proves only who someone is. What they may do at a business is decided
per request from the address, so a switch changes no privilege the token carries.

The [research](../research/identity/switching-business.md) found two models. Identity providers that keep the
organization in the token, such as WorkOS, Auth0, and Clerk, issue a new one on a switch, as OWASP asks when a
session's privilege changes. GitHub, Shopify, Vercel, and Jira name the organization in the address instead, keep
one login across organizations, and check the role in the named one. Booking software with separate businesses,
such as Fresha and Square, gives one login a role in each, and Square's switcher opens the same section at the new
business. Admin consoles show "last seen" as a rough time. The maintainer asked for the least friction for users.

## Decision

- **The address is the business.** Switching business is following a link to the same page at another business,
  and a link from an email or another tab to any business the person works for just opens. Every request still
  checks the role at the business its address names, and fails closed (`v5.0.0-8.4.1`).
- **A switch issues no new token.** A token is issued on every login, and ended on logout and when a role or account
  is removed, as ADR-0040 and ADR-0096 say. ASVS 7.2.4 asks for a new token on authentication, which a switch is not,
  and the token carries no business to rotate. ADR-0040's Sessions section reads this way from now on.
- **The switcher sits at the header's left,** as in Vercel, Slack, Linear, Shopify, and Fresha, which in the
  settings shell is the sidebar's top, where Linear's sits, naming the current
  business, or on a staff member's own pages the one they used last. It opens a list of links, one per business the
  person works for, each to the same page there, or that business's home where the page is one only some roles see.
  It is a disclosure that works without script, and lists other businesses only for people at more than one.
- **"Last seen" is kept per role.** A request at a business records the time on that role when the record is more
  than five minutes old, so a busy session writes at most once in five minutes per business. The Team page shows it
  as a rough time, such as "just now" or "3 days ago", and "Not seen yet" for someone who has not opened the business.
- **A staff member's own pages name the business they used last,** by "last seen", or the one they joined first if
  they have opened none, replacing ADR-0096's first business. Login lands on those pages naming it, until #158 gives
  a business a home to land on.

## Alternatives considered

- **A current business in the session, with a "Switch to" page for links to another.** It meets ADR-0040 as
  written, but adds a step to every link across businesses, such as one in an owner's email, and protects nothing
  the per-request role check does not.
- **A current business in the session, switched on any page load.** No extra step, but the new token on a page load
  races any other request still carrying the old one, which is then ended and logged out.
- **"Last seen" from the session table.** No new column, but sessions end and are deleted, and one session spans
  businesses, so it cannot say which business someone used.

## Consequences

- A migration adds `last_seen_at` to `staff_roles`, with a function that records it under row security.
- The staff store's first business becomes the last used one, and the staff header gains the switcher.
- Until #158 gives a business a home, a business page exists only for those who may see its team, so the switcher
  and the sidebar's business group list only those businesses.
- #158's Team page acceptance is met, including "last seen". Its header switcher is met too, and its mock-ups may
  restyle it.
- If a staff session ever caches a business's authorization, a switch must issue a new token again.
- A business that later wants stricter rules, such as GitHub's SSO session per organization, adds a check per
  request on top of the one login.

## Sources

- [OWASP ASVS 5.0.0, V7 Session Management](https://github.com/OWASP/ASVS/blob/v5.0.0/5.0/en/0x16-V7-Session-Management.md),
  7.2.4.
- [WorkOS AuthKit sessions](https://workos.com/docs/authkit/sessions.md), and the other sources in the
  [research](../research/identity/switching-business.md).
