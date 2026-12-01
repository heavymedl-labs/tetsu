# Architecture Decision Records

Each ADR records one decision with its context, alternatives, consequences,
and sources. To add one, copy [template.md](template.md), take the next
number, and add a row below. Never renumber.

| ADR | Title | Read when | Status |
| --- | --- | --- | --- |
| [0001](0001-how-we-work.md) | How we work | Changing how we record decisions or agent rules | Accepted |
| [0002](0002-platform-and-verticals.md) | Platform and verticals | Deciding what is platform and what is vertical | Accepted |
| [0003](0003-architecture.md) | Architecture | Structuring modules, ports, or deployment | Accepted |
| [0004](0004-security.md) | Security | Touching identity, tenant data, payments, or secrets | Accepted |
| [0005](0005-testing-and-performance.md) | Testing and performance | Setting tests, rigor tiers, or benchmarks | Accepted |
| [0006](0006-diagrams.md) | Diagrams | Drawing diagrams | Accepted |
| [0007](0007-server-stack.md) | Server stack | Choosing or using server libraries: HTTP, Postgres, templates, migrations | Accepted |
| [0008](0008-benchmark-harness.md) | Benchmark harness | Running benchmarks | Accepted |
| [0009](0009-defer-generated-queries.md) | Defer generated queries | Writing database queries | Accepted |
| [0010](0010-evaluating-technology.md) | Evaluating technology | Adopting a framework, library, service, or tool | Accepted |
| [0011](0011-server-stack-guardrails.md) | Server stack guardrails | Setting timeouts, statement caching, or migration locks | Accepted |
| [0012](0012-first-hosting-and-deploys.md) | First hosting and deploys | Deploying, or moving to a new host or paid plan | Accepted |
| [0013](0013-postgres-tls.md) | Postgres TLS | Connecting to Postgres | Accepted |
| [0014](0014-checks-and-duties.md) | Checks and duties | Changing a check, duty, or the quality bar | Accepted |
| [0015](0015-rust-checks.md) | Rust checks | Changing a Rust tool or limit | Accepted |
| [0016](0016-crate-layout-and-coverage.md) | Crate layout and coverage by tier | Adding a crate or module, or setting its tier | Accepted |
| [0017](0017-format-and-lint.md) | Format and lint | Adding a formatter, linter, or language, or changing a hook | Accepted |
| [0018](0018-demo-businesses-as-data.md) | Demo businesses as data | Adding a demo, seeding, or changing the seed file format | Accepted |
| [0019](0019-seed-format-versions.md) | Seed format versions | Changing the seed file format | Accepted |
| [0020](0020-branch-coverage.md) | Branch coverage | Setting coverage limits, or moving a crate to Tier 1 | Accepted |
| [0021](0021-module-public-surface.md) | Module public surface | Deciding what a module exports | Accepted |
| [0022](0022-benchmark-image-tag.md) | Benchmark image tag | Changing how the benchmark image is built or tagged | Proposed |
| [0023](0023-ci-on-demand.md) | CI on demand | Changing when CI runs, or what it runs | Accepted |
| [0024](0024-secrets.md) | Secrets | Adding, storing, or rotating a secret, or changing the secret scan | Superseded by 0027 |
| [0025](0025-dependency-checks.md) | Dependency checks | Adding a dependency, or handling an advisory or license | Superseded by 0028 |
| [0026](0026-security-target.md) | Security target | Building identity, tenant data, or payments, or planning a security review | Superseded by 0029 |
| [0027](0027-secrets-revised.md) | Secrets, revised | Adding, storing, or rotating a secret, or changing the secret scan | Accepted |
| [0028](0028-dependency-checks-revised.md) | Dependency checks, revised | Adding a dependency, or handling an advisory or license | Accepted |
| [0029](0029-security-target-revised.md) | Security target, revised | Building identity, tenant data, or payments, or planning a security review | Accepted |
| [0030](0030-front-end-model.md) | Front-end model | Building pages, components, themes, or anything a business embeds | Superseded by 0031 |
| [0031](0031-front-end-model-revised.md) | Front-end model, revised | Building pages, islands, themes, embeds, or the security headers | Accepted |
| [0032](0032-styling-engine.md) | Styling engine | Styling pages or templates, or using Tailwind Plus | Accepted |
| [0033](0033-deploys-on-demand.md) | Deploys on demand | Deploying, rolling back, or publishing the image | Accepted |
| [0034](0034-front-end-build.md) | Front-end build | Building or serving front-end assets, or adding a Node tool | Accepted |
| [0035](0035-component-sources-and-look.md) | Component sources and look | Building a page or component, or choosing colors or type | Accepted |
| [0036](0036-build-assets-where-used.md) | Build front-end assets where they are used | Building or deploying the site, or changing how assets are built | Accepted |
| [0037](0037-fictional-customers-on-tetsus-page.md) | Fictional customers on Tetsu's page | Writing content for Tetsu's own pages | Accepted |
| [0038](0038-color-scheme-control.md) | A color-scheme control without script | Changing colors, the color schemes, or the header's control | Superseded by 0070 |
| [0039](0039-response-compression-and-page-budget.md) | Response compression and a page budget | Changing how responses are sent, adding page weight, or a page that holds a secret | Accepted |
| [0040](0040-identity-and-sign-in.md) | Identity and login | Building login, signup, accounts, sessions, or anything admins use | Accepted |
| [0041](0041-account-recovery.md) | Account recovery | Building recovery, recovery codes, anything that replaces a credential, or any link between an account and a client profile | Accepted |
| [0042](0042-tenant-isolation.md) | Tenant isolation | Storing tenant data, adding a table or module schema, writing a query, or adding a database role | Accepted |
| [0043](0043-domain-event-delivery.md) | Domain event delivery | Recording or consuming a domain event, or sending a webhook | Accepted |
| [0044](0044-email-delivery.md) | Email delivery | Sending email, or choosing an email provider | Accepted |
| [0045](0045-operations-baseline.md) | Operations baseline | Logging, auditing, backups, alerts, or recovery targets | Accepted |
| [0046](0046-property-testing.md) | Property testing | Writing property tests for Tier 1 code | Accepted |
| [0047](0047-sign-in-libraries.md) | Login libraries | Adding or upgrading a login crate, or hashing tokens and codes | Accepted |
| [0048](0048-sign-in-design.md) | Login design | Building login, sessions, staff roles, rate limits, or recovery | Accepted |
| [0049](0049-log-export.md) | Log export | Exporting logs, or changing what a log line carries off the host | Accepted |
| [0050](0050-local-settings-file.md) | Local settings file | Running `tetsu` locally, or adding a setting | Accepted |
| [0051](0051-coverage-reporting.md) | Coverage reporting | Reporting or showing test coverage | Proposed |
| [0052](0052-grafana-from-agent-sessions.md) | Grafana from agent sessions | Reading logs or alerts from a session, or changing Grafana | Accepted |
| [0053](0053-supported-browsers.md) | Supported browsers | Using newer CSS or HTML, or setting build targets | Proposed |
| [0054](0054-browser-tests.md) | Browser tests | Changing pages, styles, or interactions, or testing in a browser | Proposed |
| [0055](0055-fault-injection-tests.md) | Fault injection tests | Testing how Tetsu handles Postgres or network failures | Proposed |
| [0056](0056-typescript-tests.md) | TypeScript tests | Writing or testing TypeScript in `web/` | Accepted |
| [0057](0057-operator-passkeys-before-level-2.md) | Operator passkeys and email before the Level 2 review | Building admin login, or sending email before #111 | Accepted |
| [0058](0058-test-authenticator.md) | A virtual authenticator for login tests | Testing passkey enrollment or login | Accepted |
| [0059](0059-session-controls-and-request-checks.md) | Session controls and cross-site request checks | Building sessions, logout, session lists, or checks on state-changing requests | Accepted |
| [0060](0060-database-hardening.md) | Database hardening after the design review | Writing a migration, a table, or connection settings | Accepted |
| [0061](0061-one-service-until-domains.md) | One service and two logins until Tetsu has domains | Deploying, adding a realm, or adding a database login | Accepted |
| [0062](0062-seeding-from-the-deploy.md) | Seeding the demo from Tetsu's deploy | Changing how demo businesses reach the demo | Accepted |
| [0063](0063-ci-minutes-per-run.md) | CI minutes per run | Changing what a CI run builds or caches | Accepted |
| [0064](0064-ci-skips-unchanged-work.md) | CI skips work whose inputs are unchanged | Changing which checks a CI run skips | Accepted |
| [0065](0065-arm-runner-for-checks.md) | An Arm runner for the checks job | Changing which runners CI uses | Accepted |
| [0066](0066-public-repository.md) | A public repository | Changing who can see or run the repository, or licensing it | Accepted |
| [0067](0067-sign-in-after-a-first-passkey.md) | Logging in after a first passkey | Building invites, joining, or signup for any realm | Accepted |
| [0069](0069-logged-in-on-joining.md) | Logged in on joining | Building joining or freshness for admins and staff | Accepted |
| [0070](0070-a-remembered-color-scheme.md) | A remembered color scheme, in the footer | Changing the color scheme control or what it remembers | Accepted |
| [0071](0071-readable-logs-in-a-terminal.md) | Readable logs in a terminal | Changing how log lines are laid out | Accepted |
| [0072](0072-rate-limits-by-network-address.md) | Rate limits by network address | Changing rate limits or how a requester's address is read | Accepted |
| [0073](0073-settings-files-per-environment.md) | Settings files per environment | Running `tetsu` against a hosted environment, or keeping its secrets | Accepted |
| [0074](0074-operator-email-in-development.md) | Operator email in development | Sending email, changing the mail provider, or changing how admins are invited | Accepted |
| [0075](0075-github-secret-scanning.md) | GitHub secret scanning | Changing the secret scan, or GitHub's security settings | Accepted |
| [0076](0076-pull-requests-from-contributors.md) | Pull requests from contributors | Taking a contributor's change, or changing who reviews what | Accepted |
| [0077](0077-doubt-mode-in-the-fresh-review.md) | Doubt mode in the fresh review | Reviewing a risky change, or changing the fresh review | Accepted |
| [0078](0078-mail-settings-from-one-place.md) | Mail settings from one place | Setting mail settings, or supplying them from a secret manager | Accepted |
| [0079](0079-no-mail-provider-before-a-domain.md) | No mail provider before a domain | Choosing a mail provider, or sending the demo's email | Accepted |
| [0080](0080-event-rows-past-their-use.md) | Event rows past their use | Removing outbox or inbox rows, or replaying a stopped event | Accepted |
| [0081](0081-recording-refused-requests.md) | Recording refused requests | Refusing a request at a check, or changing what a refusal records | Accepted |
| [0082](0082-a-postgres-skill-for-database-work.md) | A Postgres skill for database work | Writing or reviewing SQL, migrations, or schema | Accepted |
| [0083](0083-formatting-templates-and-minifying-pages.md) | Formatting templates and minifying pages | Writing a template, testing a page's HTML, or changing how pages are sent | Accepted |
| [0084](0084-realm-routes.md) | Realm routes | Adding or naming a realm's page or route | Accepted |
| [0085](0085-admins-not-operators.md) | Admins, not operators | Naming anything for the people who work for Tetsu itself | Accepted |
| [0086](0086-the-account-area-is-the-admins-home.md) | The account area is the admins' home | Adding an admin page, or a home to any realm | Accepted |
| [0087](0087-one-log-in-button.md) | One "Log in" button, routed by a remembered realm | Changing the site header's login, or where a realm's login starts | Accepted |
| [0088](0088-admins-apart-from-staff.md) | Admins apart from staff, one login flow in code | Storing accounts for a realm, or sharing login code across realms | Accepted |
| [0089](0089-staff-join-and-login.md) | Staff join and log in | Building staff sign-in, invites, or staff tables | Accepted |
| [0090](0090-a-session-table-per-realm.md) | A session table per realm | Storing a realm's sessions | Accepted |
| [0091](0091-realm-sql-rendered-from-one-source.md) | Realm SQL rendered from one source | Writing SQL a realm shares with another | Accepted |
| [0092](0092-a-service-per-realm-before-domains.md) | A service per realm before domains | Deploying, adding a realm, or setting a realm's host | Accepted |
| [0093](0093-log-in-leads-to-staff.md) | "Log in" leads to staff login | Changing the site header's login, or where admins log in | Accepted |
| [0094](0094-realm-paths-at-the-root-of-their-hosts.md) | Realm paths at the root of their hosts | Adding a realm's page, link, or redirect, or serving realms locally | Accepted |
| [0095](0095-the-color-scheme-on-a-preferences-page.md) | The color scheme on a Preferences page | Changing where a person picks the color scheme, or a page's footer | Accepted |
| [0096](0096-staff-permissions-and-the-team-page.md) | Staff permissions and the Team page | Adding a staff permission or check, or changing a business's Team page | Accepted |
| [0097](0097-saving-recovery-codes.md) | Saving recovery codes | Changing how staff make, save, or replace recovery codes | Accepted |
| [0098](0098-switching-business-by-link.md) | Switching business by link | Moving staff between businesses, or changing what a staff session holds | Accepted |
| [0099](0099-the-notification-address.md) | The notification address | Adding, confirming, or using a staff member's notification address, or emailing a code | Accepted |
| [0100](0100-demo-owners-through-the-seed.md) | Demo owners through the seed | Changing who owns a demo business, the seed format, or creating a business with its owner | Accepted |
| [0068](0068-no-demo-note.md) | No demo note | Changing what marks a demo page | Proposed |

## Open decisions

Each is a **Decision needed** issue and becomes an ADR once decided. Work
that depends on one waits for it. The
[Market Scan](../research/market-scan/platform-implications.md) has a leading
option for most of them.

- [How verticals extend platform behavior](https://github.com/heavymedl-labs/tetsu/issues/7)
- [Payment processors and adapters](https://github.com/heavymedl-labs/tetsu/issues/10)
- [Public API design](https://github.com/heavymedl-labs/tetsu/issues/12)
- [Data import from competitors](https://github.com/heavymedl-labs/tetsu/issues/13)
- [Front ends: the staff app and native apps](https://github.com/heavymedl-labs/tetsu/issues/14); ADR-0031 decided customers on the web
- [Payroll: build or integrate](https://github.com/heavymedl-labs/tetsu/issues/15)
- [Time zones and recurring schedules](https://github.com/heavymedl-labs/tetsu/issues/21)
- [Data export, retention, and deletion](https://github.com/heavymedl-labs/tetsu/issues/22)
- [An optional personal profile across businesses](https://github.com/heavymedl-labs/tetsu/issues/117)
- [How businesses sign up and pay for Tetsu](https://github.com/heavymedl-labs/tetsu/issues/23)
- [Support access to tenant accounts](https://github.com/heavymedl-labs/tetsu/issues/24)
- [Money: currencies, rounding, and tax](https://github.com/heavymedl-labs/tetsu/issues/26)
- [Load test tools, latency budgets, and memory measurement](https://github.com/heavymedl-labs/tetsu/issues/37)
- [Fault injection tests, proposed as ADR-0055](https://github.com/heavymedl-labs/tetsu/issues/130)
- [The benchmark image tag rule, proposed as ADR-0022](https://github.com/heavymedl-labs/tetsu/issues/75)
- [Whether the benchmark harness keeps monoio](https://github.com/heavymedl-labs/tetsu/issues/94)
- [How long to override markdownlint-cli2's vulnerable dependencies](https://github.com/heavymedl-labs/tetsu/issues/95)
- [Object storage for files](https://github.com/heavymedl-labs/tetsu/issues/99)
- [Whether a CDN serves Tetsu's assets and pages](https://github.com/heavymedl-labs/tetsu/issues/100)

## Finding sources

Each ADR cites one of these catalogs or a primary source.

| Catalog | Use it for |
| --- | --- |
| [Microsoft Azure: Cloud design patterns](https://learn.microsoft.com/en-us/azure/architecture/patterns/) | Reliability and data patterns: retry, circuit breaker, CQRS, anti-corruption layer. Provider-neutral despite the branding |
| [AWS Prescriptive Guidance: Cloud design patterns](https://docs.aws.eu/prescriptive-guidance/latest/cloud-design-patterns/introduction.html) | Hexagonal architecture, transactional outbox, saga, strangler fig for migrations |
| [AWS SaaS Lens](https://docs.aws.amazon.com/wellarchitected/latest/saas-lens/saas-lens.html) | Multi-tenancy: isolation models, tenant onboarding, noisy neighbors |
| [Fowler: Patterns of Enterprise Application Architecture](https://martinfowler.com/eaaCatalog/) | Application internals: Money, Repository, Unit of Work, optimistic locking |
| [Richardson: microservices.io](https://microservices.io/patterns/) | Data consistency and messaging: transactional outbox, saga, idempotent consumer |
| [Hohpe and Woolf: Enterprise Integration Patterns](https://www.enterpriseintegrationpatterns.com/patterns/messaging/) | Messaging and integrations: process manager, channels, routing |
| [Evans: Domain-Driven Design Reference](https://www.domainlanguage.com/ddd/reference/) | Aggregates, bounded contexts, domain events, anti-corruption layer |
| [Rust Design Patterns](https://rust-unofficial.github.io/patterns/) | Rust idioms: newtype, builder, RAII guards |
| [OWASP Cheat Sheet Series](https://cheatsheetseries.owasp.org/) | Security: authentication, sessions, password storage, access control |
