# Demo owners

Researched 2026-12-01 for [#111](https://github.com/heavymedl-labs/tetsu/issues/111)'s sub-slice 7: the maintainer
owns every demo business. What is settled is not repeated here: demo businesses are seed files in a private
repository ([ADR-0018](../../adr/0018-demo-businesses-as-data.md)), every format change raises its version
([ADR-0019](../../adr/0019-seed-format-versions.md)), the maintainer owns them through the "create a business with
its owner" use case and is invited through `tetsu staff invite`, and no code bypasses login
([ADR-0040](../../adr/0040-identity-and-sign-in.md)). Sources were read through search summaries on 2026-12-01.

## Summary

Platforms that let a developer make test businesses attach each one to an account that already exists and is signed
in. Nobody is invited to their own test business. Shopify makes the partner who creates a development store its
owner, and a handover makes the client a staff member before ownership moves. Stripe gives the person who creates a
sandbox its highest role. Square's developer console creates test seller accounts under the developer's own login,
and opens each one's dashboard from there. None of them creates a login for a person who has not enrolled.

## Leaders

| Product | Who owns a new test business | How they reach it | Source |
| --- | --- | --- | --- |
| Shopify | The partner who creates the development store | From the partner's own dashboard, with no invite; a client must set up a staff account before ownership moves to them | [Shopify](https://help.shopify.com/en/partners/dashboard/managing-stores/hand-off-development-stores) |
| Stripe | The person who creates the sandbox, who gets the Super Administrator role | From their own dashboard; others see it only if its access level lets them | [Stripe](https://docs.stripe.com/sandboxes/dashboard/manage-access) |
| Square | The developer, whose console holds up to ten test seller accounts | A "Square Dashboard" link beside each account, under the developer's login | [Square](https://developer.squareup.com/docs/testing/sandbox) |

## What this means for Tetsu

- **Grant the owner role to a staff member who has joined; never create one.** That matches all three, and keeps
  `v5.0.0-6.3.2`: no account exists without a person enrolling it. A seed file whose owner has not joined still
  creates the business, and says to invite them with `tetsu staff invite`, which already prints the link only to a
  terminal.
- **Make granting idempotent and run it for every file on every seed.** Seeding skips a business that exists, so
  without this an existing demo would never gain its owner. Running it each time is the update path ADR-0040 asks
  #20 to choose, and it needs no reset.
- **Name the owner in the file.** ADR-0040 says the format gains the owner in a new version. A per-file owner also
  lets a demo made for a client be owned by that client later.
- **Look businesses up in one query.** Owning every demo puts every one in each staff page's business group, which
  makes two Tenancy queries per business today.
