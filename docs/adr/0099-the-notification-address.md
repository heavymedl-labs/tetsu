# 0099. The notification address

- Status: Accepted
- Date: 2026-11-28
- Amended the same day, with the maintainer's approval, after the fresh review: how the limit is kept, the code email's
  key, confirming after the login ages, and which addresses each notice reaches

## Context

[#111](https://github.com/heavymedl-labs/tetsu/issues/111)'s sub-slice 6b builds the notification address
[ADR-0041](0041-account-recovery.md) asks owners to confirm: an email other than their account's, so a recovery of an
owner is never told only to the inbox it may be using. Adding one needs a passkey login within ten minutes and sends a
notice. [ADR-0040](0040-identity-and-sign-in.md) and [ADR-0047](0047-sign-in-libraries.md) set how email codes are
made and kept, and NIST asks that an account support at least two notification addresses and that notices go to all
of them.

The [research](../research/identity/notification-address.md) found that Google and Microsoft confirm a second email
with a short code sent to it and typed where it was added, that codes live minutes and allow a few wrong tries, and
that ASVS caps an out-of-band code at ten minutes, bound to the request that made it. Production sends no email until
[#151](https://github.com/heavymedl-labs/tetsu/issues/151), so an owner there could not read a code.

## Decision

- **Every staff member may set one notification address,** on their own account, not per business, at
  `/settings/notification-address`, which their Security page links to with the address or "None". It must differ
  from their account's email, ignoring case. Owners must have one once the rule below applies; for others it is
  offered, as NIST asks.
- **Asking for a code needs a passkey login within ten minutes,** as making recovery codes does (`v5.0.0-7.5.1`), and
  a page without one asks for a login first. Typing the code does not: the session that asked may type it until the
  code ends, so a login that ages while the email arrives does not waste the code.
- **A six-digit code confirms it.** Tetsu emails a code from a secure random source to the new address, stores only
  its SHA-256 hash, and asks for it on the same page. It is good for ten minutes, once, for the session that asked,
  and for five wrong tries; then a new code is needed (`v5.0.0-6.5.1`, `v5.0.0-6.5.4`, `v5.0.0-6.5.5`,
  `v5.0.0-6.6.2`). A staff member has one code in play at a time, and a new request replaces it. Each staff member
  may ask for five codes in any hour, counted over the hour before each request, since each sends an email
  (`v5.0.0-6.6.3`). The email goes under a random key, never one made from the code.
- **The address counts once confirmed,** replacing any earlier one. Removing it needs the same fresh login and no
  code.
- **Each change sends a notice** to the account's email, the address it confirms, and the address it replaces or
  removes, as they were at the change however late the notice goes, naming what changed. Every other staff notice,
  such as a new passkey or new recovery codes, goes to the account's email and the address confirmed when it is sent.
- **Owners are sent to add one only once mail reaches real inboxes.** Until #151, the rule that an owner without a
  confirmed address is sent to add one, as recovery codes are (ADR-0097), is not built; #151 builds it, since before
  then no owner in production could read a code.

## Alternatives considered

- **A link in the email instead of a code.** One click, but the person who receives it may not be the one who asked,
  as in the Google recovery-email scam, and a link confirms whatever page sent it. A code typed on the asking page
  binds it to that request.
- **The rule for owners now.** It meets ADR-0041 at once, but every owner in production would be sent to a page whose
  code never arrives, the kind of loop the codes page caused on 2026-11-28.
- **A notification address per business.** Staff identity is global (ADR-0048), and a recovery tells the person, not
  a business, so one address per person is enough.
- **Longer codes, or more tries.** More digits ease guessing little once tries are limited, and more tries help only
  someone guessing.

## Consequences

- Identity gains the address on its staff, a table of pending codes that also counts the codes sent in the hour before
  each request, and the page. Staff notices gain a second recipient, and a notice of a change goes to the addresses
  that change reached, kept with its time, since an event never carries an address; how long they are kept is
  [#22](https://github.com/heavymedl-labs/tetsu/issues/22)'s.
- The code's email goes under a random key, never one made from the code, which has only a million values.
- #151's acceptance gains the rule for owners, with its page tests.
- Using the address in a recovery is [#113](https://github.com/heavymedl-labs/tetsu/issues/113)'s.

## Sources

- [OWASP ASVS 5.0.0, V6 Authentication](https://github.com/OWASP/ASVS/blob/v5.0.0/5.0/en/0x15-V6-Authentication.md),
  6.5 and 6.6.
- [NIST SP 800-63B-4, Authenticator event management](https://pages.nist.gov/800-63-4/sp800-63b/events).
- The other sources in the [research](../research/identity/notification-address.md).
