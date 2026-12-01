# 0100. Demo owners through the seed

- Status: Accepted
- Date: 2026-12-01

## Context

[ADR-0040](0040-identity-and-sign-in.md) has the maintainer own every demo business through seed data, by the
"create a business with its owner" use case that business signup
([#23](https://github.com/heavymedl-labs/tetsu/issues/23)) needs. It leaves to
[#20](https://github.com/heavymedl-labs/tetsu/issues/20) how existing demos gain their owner: a reset or an update
path. Seeding runs in the deploy, where an invite link must never appear, and it skips a business that exists
([ADR-0062](0062-seeding-from-the-deploy.md)). Today the maintainer owns a demo only after running
`tetsu staff invite` for it.

The [research](../research/identity/demo-owners.md) found that Shopify, Stripe, and Square make the account that
creates a test business its owner, with no invite, and never create a login for a person who has not enrolled.

## Decision

- **Seed format 2 names each business's owner** by email, in a `[tenant.owner]` table, as
  [ADR-0019](0019-seed-format-versions.md) asks of any new field. Tetsu keeps reading format 1, whose businesses
  have no owner, until the demos repository moves.
- **Creating a business with its owner is one use case in the composition root,** since it spans two modules:
  Tenancy creates the business, then Identity makes a staff member who has joined its owner. Business signup reuses
  it, with the person who just enrolled as the owner.
- **Identity grants the owner role only to a staff member who has joined,** and never creates one, so no account
  exists without a person enrolling it (`v5.0.0-6.3.2`). Granting records an event in the business's record, and
  a role the person already holds is left as it is. An owner who has not joined is reported, and the maintainer
  invites them with `tetsu staff invite`, which prints the link only to a terminal.
- **Every seed grants each file's owner, including for a business that exists,** so the next deploy gives the
  maintainer every existing demo with no reset. A file that names a new owner adds them; seeding never removes a
  role.
- **Tetsu looks up a person's businesses in one Tenancy query,** since owning every demo puts each one in every
  staff page's business group.

## Alternatives considered

- **A reset of the demo.** It would create every business with its owner, but it loses each demo's history and
  passkeys, and the next owner added would need another.
- **Create the owner if they have not joined.** One step fewer on a fresh environment, but an account would exist
  with no one enrolling it, and its invite link would have nowhere safe to go from the deploy.
- **One owner for every demo, in a deploy setting.** No format change, but every demo would share one owner, and a
  demo made for a client could not be theirs.

## Consequences

- A fresh environment needs one `tetsu staff invite` per owner; each later deploy grants the rest.
- The demos repository moves to format 2 once a Tetsu that reads it is deployed, since its CI runs the published
  image.
- A seed file can make any joined staff member an owner of a fictional business. The demos repository is private
  and holds only fictional businesses (ADR-0018), and the event records each grant.

## Sources

- The sources in the [research](../research/identity/demo-owners.md).
- [OWASP ASVS 5.0.0, V6 Authentication](https://github.com/OWASP/ASVS/blob/v5.0.0/5.0/en/0x15-V6-Authentication.md),
  6.3.2.
