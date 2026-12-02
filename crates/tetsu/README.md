# tetsu

The binary and composition root ([ADR-0003](../../docs/adr/0003-architecture.md)). It registers every module and
names no business that uses Tetsu. Its root page names fictional customers only in a demo
([ADR-0037](../../docs/adr/0037-fictional-customers-on-tetsus-page.md)).

## Commands

| Command | What it does |
| --- | --- |
| `tetsu` | Prints the version and the registered modules |
| `tetsu setup` | Creates the database `DATABASE_URL` names if the server has none, then migrates. Never drops or changes a database that exists, so it is safe to run any time |
| `tetsu migrate` | Runs each module's new migrations |
| `tetsu seed <file or folder>` | Creates the tenants in seed files, and skips any whose slug exists |
| `tetsu seed --check <file or folder>` | Checks seed files without a database |
| `tetsu serve` | Serves what `TETSU_SERVES` names, each host at the root of its own origin: the public pages, the admin pages, and the staff pages, and delivers the events modules record to the audit record and the admins' notices, until SIGTERM or SIGINT, then finishes open requests for up to 10 seconds. Refuses to start before `migrate`, or while a tenant holds an address now reserved for Tetsu's own pages |
| `tetsu check` | Checks the server version, every isolation rule in the catalog, and that no module's role sees a tenant-owned row with no tenant set; fails naming each problem. Run as the owner role |
| `tetsu reset <schema>...` | Drops module schemas, then migrates, which builds them afresh. Only where `TETSU_DEMO` is true, and only modules' schemas; all or none |
| `tetsu replay <schema> <event id>` | Makes an event that stopped retrying due again, from the outboxes of the module whose schema recorded it |
| `tetsu rename <address> <new slug>` | Moves the tenant at an address, such as one a release has since reserved, to a new slug and its address |
| `tetsu admin create <name> <email>` | Creates an admin, prints their invite link, good once and for an hour, and emails it to them ([ADR-0074](../../docs/adr/0074-operator-email-in-development.md)). Prints a link only to a terminal |
| `tetsu admin invite <id>` | Prints a new invite link for an admin, replacing the last, and emails it if they have an address. Only to a terminal |
| `tetsu admin list` | Lists admins: ID, name, whether they are enabled, their passkeys, and the minutes left on an open invite link |
| `tetsu admin disable <id>` | Disables an admin, ending their sessions and invite link |
| `tetsu admin email <id> <email>` | Sets an admin's email address, where their invites and notices go from now on ([ADR-0074](../../docs/adr/0074-operator-email-in-development.md)) |
| `tetsu admin enable <id>` | Enables a disabled admin again; their sessions stay ended |
| `tetsu admin remove-passkeys <id>` | Removes an admin's passkeys, as when their only one is lost, and ends their sessions, so they can be invited to join again |
| `tetsu admin end-sessions <id \| --all>` | Ends one admin's sessions, or every admin's |
| `tetsu staff invite <business> <name> <email> --role owner` | Invites someone to the business at that slug as its owner, making them a staff member if the email is new, prints their invite link, good once and for seven days, replacing any open one there, and emails it to them ([ADR-0089](../../docs/adr/0089-staff-join-and-login.md)). Only to a terminal |

The deploy workflow runs `check`, `reset`, `replay`, and `rename` in production ([runbook](../../docs/operations/production.md)).

`tetsu --env <name> <command>` runs any command with the settings in `.env.<name>` in place of `.env`, such as
`cargo tetsu --env production admin create "Ada Lovelace" ada@example.com` against production. The file must exist, and the environment
still wins over it ([ADR-0073](../../docs/adr/0073-settings-files-per-environment.md)), except that the mail
settings come all from one or all from the other ([ADR-0078](../../docs/adr/0078-mail-settings-from-one-place.md)).

A folder means its `.toml` files at the top level, in name order, leaving out hidden files. One that is not a
regular file fails the run. Seeding
checks every file before it writes anything, and writes only through public use cases. A database failure partway leaves earlier tenants in place,
and a rerun skips them.

Exit codes are 0 for success, 1 for a failure, and 2 for a command or arguments it does not understand.

## Logs

`serve` writes JSON lines to standard output ([ADR-0045](../../docs/adr/0045-operations-baseline.md)), and
exports the same lines over OTLP when an endpoint is set ([ADR-0049](../../docs/adr/0049-log-export.md);
[settings](#settings)). Each request logs one `served` line with its status and milliseconds, and its `span` holds
the request ID, realm, `http.request.method` (`OTHER` for one HTTP does not define), `http.route` such as
`/{address}`, and tenant ID once a module finds one. Only those span fields are exported. Tetsu's own crates log
from info up, and other crates only warnings and errors, since no one has checked what they write; the exporter's
own crates are never exported, and their warnings, such as a refused key, stay on standard output. No line names
the path, query, or body, since those could carry a name, an email, a code, or a token. What a module reports for
the admin, such as a page that could not load, is an `ERROR` line in the request's span. A line that raises an
alert has an `alert` field, with the values ADR-0049's table lists. Other commands' output stays plain text.

## Pages and styles

Pages are Askama templates: the site's in `templates/`, each module's in its own crate, and the shell and shared
components every page uses in `web/templates/`, adapted from MIT sources and compared with Tailwind Plus
([ADR-0035](../../docs/adr/0035-component-sources-and-look.md); credits in
[THIRD-PARTY-NOTICES.md](../../THIRD-PARTY-NOTICES.md)). Light and dark follow the visitor's system setting, or the header's control for one page view
([ADR-0038](../../docs/adr/0038-color-scheme-control.md)). Vite builds `web/src/tetsu.css` with Tailwind into
`assets/build/`, which is not in git but compiled into the binary, and `serve` gives each built file at the path
Vite's manifest names, under `/assets/`, kept for a year, and the touch icon at `/favicon.ico` too, kept a day ([ADR-0034](../../docs/adr/0034-front-end-build.md),
[ADR-0036](../../docs/adr/0036-build-assets-where-used.md)). A fresh clone builds it before Cargo can compile the
crate; `scripts/check.sh` and the image build make it themselves.

The site's templates:

| Path | Holds |
| --- | --- |
| `site.html` | The head tags of Tetsu's own pages, around the shared header and footer (`web/templates/site_header.html`, `site_footer.html`), whose color scheme control (`scheme.html`) is the same `ui::scheme_control` macro each realm's Preferences page shows, labelled (ADR-0095) |
| `not_found.html` | The site's not-found page, around the shared one (`web/templates/not_found.html`), which Tenancy also shows; it and the 403 and 503 pages draw their code with `web/templates/error.html` |
| `home.html`, `home/` | The root page, which lists its sections, one file each |
| `home/art/` | Each product picture on the root page, a drawing the formatter leaves as written (ADR-0083) |
| `art/` | The wordmark and its booked slots (`brand.html`, shared with the hero board), the hero board, the figures, bands, and spot maps, drawn from rows of data where they can be, and the parts of the product pictures (`app.html`) |

Every component, such as a button, a section, its heading, a features list, or a footer column, is a macro in
`web/templates/components.html`, which every crate imports ([ADR-0035](../../docs/adr/0035-component-sources-and-look.md)).
What stays here only draws or tells Tetsu's own story.

`web/src/tetsu.css` holds the tokens and imports one file per feature, with any motion beside its feature:
`motion.css`, `figures.css`, `app.css`, `stories.css`, and `scenes.css`.

```bash
npm ci --ignore-scripts --include=dev   # once, and after the lockfile changes
npm run build                           # before cargo build or cargo run
npm run watch                           # rebuilds as templates change; restart it after adding one
```

## Run locally

Once, with the test Postgres from [AGENTS.md](../../AGENTS.md#checks) running:

```bash
cp .env.example .env
cargo tetsu setup
cargo tetsu seed crates/tetsu/tests/fixtures/sample.toml
cargo tetsu admin create "Your Name" you@example.com   # prints your invite link; with no mail server, it is not emailed
```

The test Postgres keeps its data in memory, so after it restarts the database is gone: run `cargo tetsu setup` again.
When a migration you have applied changes, `cargo tetsu reset <schema>` rebuilds that module's schema, since `.env`
sets `TETSU_DEMO`. `serve` refuses to start while a migration is unapplied or changed, and names it, but serves a database ahead of
its code, as after a rollback.

To see the email it sends, invites included, run `scripts/mailpit.py you@example.com` in another terminal, with
your admin's address. While it runs, `.env.mailpit` holds `.env`'s settings with mail sent to a local Mailpit,
shown at `http://localhost:8025`: run Tetsu with `cargo tetsu --env mailpit`, as the steps it prints say. `.env`
is never touched. Tetsu refuses mail settings exported in your shell beside the file's, so unset them first.

Then `cargo tetsu serve` serves the site at `http://localhost:8080`, admins at `http://admin.localhost:8081`, and staff at `http://app.localhost:8082`, until Ctrl+C. Settings come from `.env` for any the
environment leaves unset ([ADR-0050](../../docs/adr/0050-local-settings-file.md)), so no command needs them typed.
Stop the server when you are done.

## Settings

| Variable | Used by | Meaning |
| --- | --- | --- |
| `DATABASE_URL` | `migrate`, `seed`, `serve` | The Postgres to use, which must store text as UTF8. Required, and may not set `sslmode`. When it comes from the environment, `DATABASE_TLS`, `DATABASE_CA_FILE`, and the realms' origins must too, so a stray `.env` cannot change how that database is reached |
| `DATABASE_TLS` | `migrate`, `seed`, `serve` | `require` (the default) or `disable`, for local tests only ([ADR-0013](../../docs/adr/0013-postgres-tls.md)) |
| `DATABASE_CA_FILE` | `migrate`, `seed`, `serve` | Optional: a PEM file of certificate authorities, such as a provider's own, trusted instead of the public ones. Refused with `DATABASE_TLS=disable` |
| `TETSU_DEMO` | `serve` | `true` or `false`, with no default: whether every page says its business is a demo and asks not to be indexed, and whether the root page shows its fictional customers ([ADR-0018](../../docs/adr/0018-demo-businesses-as-data.md), [ADR-0037](../../docs/adr/0037-fictional-customers-on-tetsus-page.md)) |
| `TETSU_SERVES` | `serve` | What this service serves, with no default: one or more of `site`, `admin`, and `staff`, separated by commas. Each realm in production is a service of its own, on its own host; this machine serves all three, each realm on its origin's port ([ADR-0092](../../docs/adr/0092-a-service-per-realm-before-domains.md), [ADR-0094](../../docs/adr/0094-realm-paths-at-the-root-of-their-hosts.md)). A realm's host answers `/` as its realm's home |
| `TETSU_ADMIN_ORIGIN` | `serve` with `admin`, `admin create`, `admin invite` | The admins' origin, such as `https://admin.example.com`: their passkeys belong to its host, only it may send their pages a state-changing request, and their invite links point to it. `https`, or `http` for this machine alone, `localhost` or a name ending in `.localhost`, with no path. From `.env` only when `DATABASE_URL` is too |
| `TETSU_STAFF_ORIGIN` | `serve` with `site` or `staff`, `staff invite` | The staff's origin, such as `https://app.example.com`, as `TETSU_ADMIN_ORIGIN` is the admins'. The site's "Log in" and `/login` lead to its login |
| `TETSU_LOG_FORMAT` | `serve` | `json` or `text`. Unset, logs are text a person reads when they reach a terminal, and JSON anywhere else ([ADR-0071](../../docs/adr/0071-readable-logs-in-a-terminal.md)) |
| `TETSU_TRUSTED_PROXIES` | `serve` | How many proxies stand in front, each adding an `X-Forwarded-For` entry, from 0 to 10 with no default: `0` locally, and in production as many as its host puts in front, recorded in the [runbook](../../docs/operations/production.md). Rate limits key on the entry the first of them added ([ADR-0072](../../docs/adr/0072-rate-limits-by-network-address.md)) |
| `TETSU_SMTP_HOST` | `serve`, `admin create`, `admin invite` | Optional: the SMTP server mail goes through, over implicit TLS ([ADR-0074](../../docs/adr/0074-operator-email-in-development.md)). Without it, every message is kept for the mailbox page, except an invite, which is never kept. From `.env` only when `DATABASE_URL` is too, as are the settings below, and all of them from one place: some exported and some from a file are refused |
| `TETSU_SMTP_PORT` | as above | The server's implicit-TLS port, `465` by default |
| `TETSU_SMTP_USERNAME`, `TETSU_SMTP_PASSWORD` | as above | The server's login, required with a host. The password is a secret, never logged |
| `TETSU_SMTP_CA_FILE` | as above | Optional: a PEM certificate authority the server is also trusted by, besides the public ones, such as the local Mailpit's, which `scripts/mailpit.py` sets in `.env.mailpit` while it runs |
| `TETSU_MAIL_FROM` | as above | The address mail comes from, required with a host, on the provider's domain |
| `TETSU_MAIL_ALLOW` | as above | Optional: the addresses, separated by commas, that get real email. Every other message is kept for the mailbox page, except an invite |
| `PORT` | `serve` | The port a host sets, listened on at every interface. Without it, `serve` listens on `127.0.0.1:8080` |
| `OTEL_EXPORTER_OTLP_LOGS_ENDPOINT`, or `OTEL_EXPORTER_OTLP_ENDPOINT` with `/v1/logs` added | `serve` | Optional: where logs are exported over OTLP ([ADR-0049](../../docs/adr/0049-log-export.md)). HTTPS, or HTTP to this machine. Without it, nothing is exported |
| `OTEL_EXPORTER_OTLP_LOGS_HEADERS` or `OTEL_EXPORTER_OTLP_HEADERS` | `serve` | Optional: percent-encoded `name=value` pairs sent with each export, such as the backend's key |
| `OTEL_EXPORTER_OTLP_LOGS_COMPRESSION` or `OTEL_EXPORTER_OTLP_COMPRESSION` | `serve` | `none` (the default) or `gzip` |
| `OTEL_SERVICE_NAME` | `serve` | The service name the backend sees, `tetsu` by default. `OTEL_RESOURCE_ATTRIBUTES` cannot replace it |
| `OTEL_RESOURCE_ATTRIBUTES` | `serve` | Optional: percent-encoded `name=value` pairs describing this process, such as `deployment.environment.name=production` |

Any of these can also live in a local `.env` ([Run locally](#run-locally)). The logs-only export names win over the shared ones, as in every OpenTelemetry exporter. A bad export setting is
a warning, and `serve` runs without export. The exporter itself also reads OpenTelemetry's tuning names, such as
`OTEL_EXPORTER_OTLP_TIMEOUT` and `OTEL_BLRP_SCHEDULE_DELAY`; their defaults are used unless they are set.

TLS always verifies the certificate: it must chain to a public authority, or only to one in `DATABASE_CA_FILE` when
that is set, and name the host in the URL. Settings are checked before any connection, so a missing or unusable CA file fails at
start.

Errors never print the database URL or its password, and a URL with an unencoded `@` in its password is refused,
so write it as `%40`. Messages from Postgres may name the user or the database.

## Seed files

Demo businesses live in the `tetsu-demos` repository, one tenant per file
([ADR-0018](../../docs/adr/0018-demo-businesses-as-data.md)). Format 2:

```toml
format = 2

[tenant]
slug = "sample-studio"    # 1 to 63 lowercase letters, digits, and inner hyphens, not a reserved name such as assets; address /sample-studio
name = "Sample Studio"    # 1 to 100 characters

[tenant.theme]
primary = "#3A4250"       # #RRGGBB
accent = "#E5622B"

[[tenant.locations]]      # any number, in display order
name = "Main Street"      # 1 to 100 characters
time_zone = "America/Denver"  # 1 to 100 characters

[tenant.owner]            # format 2 needs it; format 1, still read, has none
email = "owner@example.com"
```

Seeding creates each business with its owner ([ADR-0100](../../docs/adr/0100-demo-owners-through-the-seed.md)): a
business that exists is skipped, but gains its owner if it has none, so a removal its owner made stands. Only a
staff member who has joined becomes owner, and a role they hold there already is left as it is. Seeding never makes a staff member, and its output names none by
email; invite an owner who has not joined with `tetsu staff invite`, and the next seed makes them owner of the rest.

Unknown fields, duplicate keys, and unknown formats fail, and two files may not share a slug. `format` is read
first, so an older binary reports a newer file as newer. Every change to the format raises it, including a new
optional field, and the binary keeps reading the previous format until the demos repository moves
([ADR-0019](../../docs/adr/0019-seed-format-versions.md)).

## Hot paths

None yet. These commands run once per deploy or demo change.

`serve` minifies every page, whichever module renders it, and sends responses in brotli or gzip when the browser
accepts them, and fonts as they are ([ADR-0083](../../docs/adr/0083-formatting-templates-and-minifying-pages.md)). The root page may
take at most 40 KB that way and its stylesheet 20 KB, which a test checks
([ADR-0039](../../docs/adr/0039-response-compression-and-page-budget.md)).
