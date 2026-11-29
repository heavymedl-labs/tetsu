# The owner's notification address

Researched 2026-11-28 for [#111](https://github.com/heavymedl-labs/tetsu/issues/111)'s sub-slice 6b: a second email
that recovery notices reach, which owners must confirm. What is settled is not repeated here: owners confirm one other
than their account's email, adding it needs a passkey login within ten minutes and sends a notice
([ADR-0041](../../adr/0041-account-recovery.md)), and email codes come from a secure random source, carry at least 20
bits, are single use, short-lived, bound to the attempt, hashed, and rate limited by attempt and requester
([ADR-0040](../../adr/0040-identity-and-sign-in.md), [ADR-0047](../../adr/0047-sign-in-libraries.md)). How Google,
Microsoft, and GitHub confirm a second email, and NIST's rule of two addresses, are in
[switching business](switching-business.md#a-second-email). Sources were read through search summaries on 2026-11-28.

## Summary

Leaders confirm a second email with a short code sent to it and typed where it was added. Codes live minutes, not
hours, and allow a handful of wrong tries before a new one is needed. ASVS caps an out-of-band code at ten minutes
and binds it to the request that made it. Production sends no email until a mail provider is chosen, so a rule that
owners must add one cannot apply there yet.

## Codes

| Source | Lifetime | Wrong tries | Source link |
| --- | --- | --- | --- |
| ASVS 5.0 6.5.5, 6.6.2 (L2) | At most 10 minutes, bound to the request that made it | Rate limited (6.6.3) | [Safeguard on 6.5.5](https://safeguard.sh/resources/blog/asvs-5-v6-5-5-code-lifetimes), [on 6.6.2](https://safeguard.sh/resources/blog/asvs-5-v6-6-2-bind-oob-to-request) |
| Auth0 passwordless email | 3 minutes by default | 3 per code, then a new code | [Auth0 best practices](https://auth0.com/docs/authenticate/passwordless/best-practices.md) |
| Auth0 email MFA | 5 minutes | 10 failed codes, then a wait | [Auth0 support](https://support.auth0.com/center/s/article/Email-MFA-Code-Expiration) |
| Okta | Not given | 5, fixed | [Okta support](https://support.okta.com/help/s/article/otp-verification-attempts-limitations) |
| Google recovery email | Not given | Not given | 6 digits, typed on the page ([Google](https://guidebooks.google.com/online-security/protect-your-google-account/add-recovery-options)) |

The ASVS lines come from a secondary summary of 5.0, matching ASVS 4.0's 2.7.2 and 2.7.3.

## What this means for Tetsu

- **Six digits, ten minutes, five wrong tries.** Six digits carry 20 bits, ASVS's floor, and match Google. Ten
  minutes is ASVS's ceiling and leaves time for slow mail. Five tries, as Okta allows, then a new code: with one
  code in play at a time, a guesser has five chances in a million per email sent.
- **Typed where it was added,** by the session that asked, so the code is bound to that request and a stranger who
  receives a code has nothing to click.
- **Sending is limited,** since each code sends an email, as the Team page's invites are.
- **The rule that owners add one waits for mail.** Until [#151](https://github.com/heavymedl-labs/tetsu/issues/151)
  brings a mail provider, production keeps every message for the operators' mailbox, so no owner could read a code.

## Gaps

- Google's and Microsoft's code lifetimes and try limits were not found.
- The ASVS 5.0 wording of 6.5.5 and 6.6.2 was read through a summary, not the standard.
