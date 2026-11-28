# 0097. Saving recovery codes

- Status: Accepted
- Date: 2026-11-28
- Amends [ADR-0041](0041-account-recovery.md) and [ADR-0069](0069-logged-in-on-joining.md): the session joining
  began may make a staff member's first set of codes

## Context

[#111](https://github.com/heavymedl-labs/tetsu/issues/111)'s sub-slice 5 has staff save the recovery codes
[ADR-0041](0041-account-recovery.md) requires: ten codes, each shown once and stored as a hash, made or replaced only
after a fresh passkey login, with a notice. Using a code to recover is
[#113](https://github.com/heavymedl-labs/tetsu/issues/113)'s. ADR-0069 makes the session joining began never fresh,
so a person who has just joined could not make the codes ADR-0041 asks them to save then.

The [research](../research/identity/saving-recovery-codes.md) found that GitHub, Google, and Shopify hand out ten or
so codes at setup, offer download, print, and copy, ask the person to confirm they saved them, and replace a set at
once when a new one is made. Unlike Tetsu, they let a person view the same codes again. ADR-0041 keeps hashing them,
since ASVS and NIST accept a saved code that cannot be read back, and a person who lost theirs makes new ones.

## Decision

- **The joining session may make the first set.** It may make a staff member's codes within 10 minutes of joining,
  while no saved set exists. That proves the same as joining did: the invite link and the passkey just made. Any
  other set needs a passkey login within 10 minutes, as ADR-0041 says, and the database decides both.
- **A staff member without a saved set is sent to save one,** from every staff page but the codes page, and from
  every change to a business, so staff who joined before this decision save theirs at their next login. Logging out,
  ending their own sessions, adding a passkey, and accepting an invite still work, since each only guards or reaches
  their own account.
- **The codes page is `/settings/recovery-codes`.** It shows ten codes in groups of five, five, five, four, and four,
  with Download, as `tetsu-recovery-codes.txt`, Copy, and Print, made in the browser from the page, since the server
  cannot read the codes again. A box saying they are saved, then Continue, saves the set. The page is never stored,
  and sends a referrer to Tetsu alone, as every admin page does, since without one its forms are refused.
- **Making a set replaces the old one at once,** and a set not yet saved counts as none, so a person who leaves
  without saving is sent back to make another.
- **Security shows how many codes are left and when the set was made,** with Make new codes after a fresh login.
- **Every set made sends a notice** to the staff member, and records an event, never a code (`v5.0.0-16.2.5`).
- **Admins get no codes,** since operators cannot use them (ADR-0041).

## Alternatives considered

- **Asking for the passkey again on the codes page.** Fresher proof, but a second passkey prompt moments after the
  first, for no stronger evidence than joining gave.
- **Typing a code back to confirm.** Proves a code was copied, not that the set was kept, and adds a step leaders
  skip.
- **Showing the same codes again, as the leaders do.** Needs codes that can be read back; ADR-0041 hashes them.

## Consequences

Every staff member saves codes before using Tetsu, and #113 can rely on them. A person who closes the page before
saving makes a new set next time. Production sends no email ([ADR-0079](0079-no-mail-provider-before-a-domain.md)),
so the notice is kept for the mailbox page there.

**Revisit** when #113 builds recovery, or when customers are offered codes.

## Sources

- [Saving recovery codes](../research/identity/saving-recovery-codes.md), read 2026-11-28, with its sources: GitHub
  Docs, Google Account Help, and Shopify Help Center.
- [Recovery and incidents](../research/identity/recovery-mfa-incidents.md), for ASVS 5.0.0 V6.5 and NIST SP
  800-63B-4's saved recovery codes.
