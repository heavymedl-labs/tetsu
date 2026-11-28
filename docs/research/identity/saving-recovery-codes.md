# Saving recovery codes

Researched 2026-11-28 for [#111](https://github.com/heavymedl-labs/tetsu/issues/111)'s sub-slice 5: staff saving
recovery codes when they join, and replacing them later. What is settled is not repeated here: ten codes, each 23
characters from a 32-character alphabet, shown once, used once, stored as SHA-256 hashes, with a notice and a fresh
passkey login to make or replace them ([ADR-0041](../../adr/0041-account-recovery.md),
[ADR-0047](../../adr/0047-sign-in-libraries.md)), and the standards behind them
([recovery and incidents](recovery-mfa-incidents.md)). Using a code to recover is
[#113](https://github.com/heavymedl-labs/tetsu/issues/113)'s. Sources were read through search summaries on
2026-11-28.

## Summary

Leaders hand out ten or so codes at setup, offer download, print, and copy, and ask the person to confirm they saved
them before going on. A new set replaces the old one at once. They differ from Tetsu in one way: GitHub, Google, and
Shopify let a logged-in person view the same codes again, so they keep them readable, where ADR-0041 hashes them and
shows each set only once. Shopify's lockout threads show the cost of a set that was never saved: the person searches
their devices for the downloaded file.

## How leaders hand codes out

| Product | Count | Saving | Later | Source |
| --- | --- | --- | --- | --- |
| GitHub | 16 | Download, print, or copy at setup; recommends a password manager | View or download any time under Password and authentication; generating new ones invalidates the old | [GitHub Docs](https://docs.github.com/en/authentication/securing-your-account-with-two-factor-authentication-2fa/configuring-two-factor-authentication-recovery-methods) |
| Google | 10, 8 digits | Shown at setup, can be printed or downloaded | Show codes, then Get new codes; the old set stops working | [Google Help](https://support.google.com/accounts/answer/1187538), [Workspace update](https://workspaceupdates.googleblog.com/2021/10/updated-flows-for-managing-backup-codes.html) |
| Shopify | 10, 12 digits | Print, copy, or download, as `shopify_recovery_codes` | View codes under Manage account, Security; Generate new codes once all are used | [Shopify Help](https://help.shopify.com/en/manual/your-account/logging-in/two-step-authentication/recovery-codes), [Community](https://community.shopify.com/t/how-can-i-regain-access-to-my-account-without-the-authenticator-app-or-recovery-codes/417681) |

**Takeaways:**

- **Ten codes, with download, print, and copy,** is the common shape. A downloaded file with a plain name is what
  locked-out people find later.
- **Saving is confirmed before going on.** Setup does not finish until the person says they have the codes.
- **A new set replaces the old one at once,** and the settings row shows when codes exist.
- **Viewing codes again is the one difference.** Tetsu's codes are hashed, so a person who lost them makes a new set
  instead, which needs a fresh passkey login and sends a notice, as ADR-0041 decides.

## What this means for Tetsu

- **A staff member without saved codes is sent to save them,** on the next page they open, so staff who joined
  before this slice, such as the demo's owner, save theirs at their next login.
- **Joining's session is never fresh** ([ADR-0069](../../adr/0069-logged-in-on-joining.md)), yet ADR-0041 asks for
  codes when the account is made. Either the first set is made from the session joining began, while it is new and
  no saved set exists, or the person proves their passkey again on the codes page.
- **Codes are shown on a page that is never stored,** with `Cache-Control: no-store` and no referrer, and the
  download is made in the browser from the page itself, since the server cannot read the codes again.
- **Admins get none,** since operators cannot use codes (ADR-0041).

## Gaps

- No source said whether the leaders' codes are hashed or encrypted at rest, only that they can be viewed again.
- Production sends no email ([ADR-0079](../../adr/0079-no-mail-provider-before-a-domain.md)), so the notice for
  new codes is kept for the mailbox page there, and reaches an inbox only locally, through Mailpit.
