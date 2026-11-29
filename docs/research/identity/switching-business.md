# Switching business

Researched 2026-11-28 for [#111](https://github.com/heavymedl-labs/tetsu/issues/111)'s sub-slice 6: switching
business, "last seen" on the Team page, and the owner's notification address. What is settled is not repeated here:
staff addresses name their business ([ADR-0084](../../adr/0084-realm-routes.md)), every request reads the role
([ADR-0096](../../adr/0096-staff-permissions-and-the-team-page.md)), a switch issues a new session token
([ADR-0040](../../adr/0040-identity-and-sign-in.md)), and owners confirm a notification address
([ADR-0041](../../adr/0041-account-recovery.md)). The switcher's place in the header and the two switching models
are in [account area and dashboards](account-area-and-dashboards.md). Sources were read through search summaries
and fetched pages on 2026-11-28, and widened the same day to more leaders and to booking software.

## Summary

Two models exist. Identity providers that put the organization in the token, such as WorkOS, Auth0, and Clerk, issue
a new token on every switch. Products whose addresses name the organization, such as GitHub, Shopify, Vercel, and
Jira, keep one login across organizations and check the person's role in the named one on each request. Booking
software splits the same way: one business with several locations shares one staff profile, while separate
businesses, as in Fresha and Square, share one login and set a role in each. Square's switcher opens the same page at
the new business, or its home where that page does not exist. Admin consoles show "last seen" as a rough time.
Google and Microsoft confirm a second email with a code sent to it, and NIST requires at least two notification
addresses per account.

## Leaders: the organization in the token or in the address

| Product | Where the organization lives | How a switch happens | Source |
| --- | --- | --- | --- |
| WorkOS AuthKit | The access token's `org_id` and role | Refresh the session with an `organization_id`; refused unless the session may use it | [WorkOS sessions](https://workos.com/docs/authkit/sessions.md), [changelog](https://workos.com/changelog/organization-switching-apis) |
| Auth0 Organizations | The token; one organization active at a time | Authorize again with the new `organization` | [Auth0 Community](https://community.auth0.com/t/user-switch-between-organization/62609) |
| Clerk | The session token's `o` claim | `setActive` with the organization | [Clerk session tokens](https://clerk.com/docs/guides/sessions/session-tokens) |
| GitHub | The address, `github.com/<org>` | Visit the organization; an organization with SAML SSO also needs its own SSO session, about 24 hours | [GitHub SSO](https://docs.github.com/en/enterprise-cloud@latest/authentication/authenticating-with-single-sign-on/about-authentication-with-single-sign-on) |
| Shopify | The address, since 2023 under one domain so "switching between stores" is smoother | Store switcher in the top bar, one Shopify ID for every store | [Shopify changelog](https://changelog.shopify.com/posts/shopify-admin-now-lives-at-admin-shopify-com), [Shopify Help](https://help.shopify.com/en/manual/your-account/shopify-admin) |
| Vercel | The address, `vercel.com/<team>/...`; a default team opens at first login | Team switcher, top left | [Vercel accounts](https://vercel.com/docs/accounts) |
| Jira | A site per organization, `<site>.atlassian.net`, under one Atlassian account | Switch site from the avatar on mobile | [Atlassian](https://support.atlassian.com/jira-cloud-ios/docs/switch-between-your-jira-sites/) |
| Linear | Workspace name, top left, under one account; logging out of one ends every session | Click the name, or O then W | [Linear workspaces](https://linear.app/docs/workspaces), [login methods](https://linear.app/docs/login-methods) |
| Notion, Slack | Workspace name or icon, top left | Pick another workspace | [Notion](https://www.notion.com/help/create-delete-and-switch-workspaces), [Slack](https://slack.com/help/articles/1500002200741-Switch-between-workspaces) |

**Takeaways:**

- **A new token on a switch belongs to the token model.** OWASP asks for a new session ID when a session's privilege
  level changes ([OWASP](https://wiki.owasp.org/index.php/OWASP_Periodic_Table_of_Vulnerabilities_-_Session_Fixation)),
  and in that model a switch changes what the token grants. Where the address names the organization, the session's
  privilege never changes, and GitHub, Shopify, and Vercel move between organizations by address under one session.
- **Every model refuses an organization the person does not belong to** (ASVS 8.4.1), and checks it on the server.
- **The next login opens a remembered organization,** as Vercel's default team does.
- **Stricter organizations add their own check,** as GitHub's SSO session per organization does, on top of the one
  login rather than in place of it.

## Booking software

| Product | Staff at several businesses | Switching | Source |
| --- | --- | --- | --- |
| Fresha | One account reaches every workspace for its email, with a role set by each | Workspace button in the top toolbar, no logout; PIN switching stays in one workspace | [Fresha: switch workspaces](https://www.fresha.com/help-center/knowledge-base/workspace-settings/101696-switch-between-workspaces), [PIN switching](https://www.fresha.com/help-center/knowledge-base/personal-account/234-set-up-and-manage-pin-switching) |
| Square | One login, added to each seller's account as a team member | Dashboard switcher, desktop only; opens the same section at the new business, or its home | [Square: switch accounts](https://squareup.com/help/us/en/article/8713-switch-between-square-accounts-in-square-dashboard) |
| Mindbody | One owner login per site | The Business app holds several accounts and toggles between them without logging out | [Mindbody Business app](https://www.mindbodyonline.com/business/education/blog/how-the-mindbody-business-app-benefits-your-staff), [QuickerNotes](https://quickernotes.freshdesk.com/support/solutions/articles/153000145807-what-s-the-difference-between-a-mindbody-owner-staff-account-) |
| Toast | One profile across a group's locations; a separate profile per location outside a group, tied to one email | Switch locations from one login inside a group | [Toast: multiple locations](https://support.toasttab.com/en/article/Assigning-Employees-to-Multiple-Locations) |
| Arketa | One email and password across studios | Move between locations without logging in and out | [Arketa universal login](https://help.arketa.com/clients/account/universal-login), [multi-location](https://arketa.com/business-type/multi-location) |
| Mangomint, GlossGenius | One business with several locations, permissions per location | Switch the calendar's location | [Mangomint](https://www.mangomint.com/features/multi-location/), [GlossGenius](https://glossgenius.com/blog/best-multi-location-salon-software) |

**Takeaways:**

- **Separate businesses share one login and set their own role,** in Fresha, Square, and Arketa. Mindbody's account
  per site, and Toast's profile per location outside a group, are what users then work around.
- **A switch keeps the person's place:** Square opens the same section at the new business. Square's apps logging
  people out on a location switch, and Boulevard's "resets", are the complaints
  ([account area and dashboards](account-area-and-dashboards.md)).
- **Locations inside one business are a separate idea,** a filter on that business's calendar, which Tetsu's
  businesses may later need without changing how staff switch between businesses.

## Last seen

- **Google Workspace** shows "Last sign in" as an approximate time, such as "2 minutes ago", and warns the data can
  lag ([Google](https://knowledge.workspace.google.com/admin/reports/view-your-users-last-sign-in)).
- **Slack** dates "Last active" to the day someone last read or sent a message
  ([Slack analytics](https://slack.com/help/articles/360057638533)).
- **Linear's** member list has a "last seen" column ([account area and dashboards](account-area-and-dashboards.md)).

A day or a rough time is enough, so the value can be written lazily rather than on every request.

## A second email

- **Google** asks for a recovery email other than the sign-in one, and confirms it with a 6-digit code sent there
  ([Google](https://guidebooks.google.com/online-security/protect-your-google-account/add-recovery-options)).
  Scammers have added victims' addresses to their own accounts to trigger genuine confirmation mail
  ([Proton](https://proton.me/blog/google-account-recovery-gmail-scam)), which a code typed on the adding page
  resists better than a link the victim clicks.
- **Microsoft** sends a security code to a new alternate email before it counts
  ([Microsoft](https://support.microsoft.com/help/12428)).
- **GitHub** lets a verified address be chosen as the backup for security notices
  ([GitHub Docs](https://docs.github.com/en/account-and-profile/how-tos/email-preferences/setting-a-backup-email-address)).
- **NIST SP 800-63B-4** says CSPs "SHALL support at least two notification addresses per subscriber account", sends
  notices to all of them, and notifies on binding an authenticator and on recovery
  ([NIST](https://pages.nist.gov/800-63-4/sp800-63b/events)). It does not require each to be confirmed.
- **ASVS 7.5.1 (L2)** requires full re-authentication before changing information used in account recovery
  ([ASVS V7](https://github.com/OWASP/ASVS/blob/v5.0.0/5.0/en/0x16-V7-Session-Management.md)).

## What this means for Tetsu

- **A new token on a switch matters only where the token carries the organization.** Tetsu's staff addresses name
  the business and every request reads the role there (ADR-0096), so a switch can be a plain link to the same page
  at another business, with nothing to rotate.
- **A current business in the session would cost a step or a race:** a "Switch to" page for every link to another
  business, or a new token on a page load, which ends the old one under any other request still carrying it.
- **A login opens the business last used,** as Vercel opens its default team.
- **"Last seen" is kept per role,** written when a request at that business finds it older than a few minutes, and
  shown as a rough time.
- **The notification address is confirmed by a code** typed on the page that added it, after a fresh passkey login,
  with a notice to the account's own email.

## Gaps

- No source said what Linear, Notion, Slack, or Stripe do with a link naming an organization other than the active
  one; GitHub, Shopify, and Vercel name it in the address.
- Booking sources are mostly help pages and marketing; none was tried with an account.
- Production sends no email ([ADR-0079](../../adr/0079-no-mail-provider-before-a-domain.md)), so an owner there
  cannot receive a confirmation code until [#151](https://github.com/heavymedl-labs/tetsu/issues/151) lands.
