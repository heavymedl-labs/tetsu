//! Demo business files (ADR-0018). These types are the file format's contract. They hold plain values and
//! convert into Tenancy's and the kernel's checked types, so the format and the domain can change separately.
//! Format 2 names each business's owner (ADR-0100).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tetsu_identity::{Accounts, Actor, Owning, StaffDirectory};
use tetsu_kernel::Address;
use tetsu_tenancy::{Color, Location, NewTenant, Slug, TenantStore, Tenants, Theme};

use crate::business::{self, Failed};

/// A path as printed, with every character [`escaped`] if it needs to be, so a file name cannot split a line,
/// drive the terminal, or reorder the text around it, and any part that holds an email written out, since a
/// deploy's log may be public (ADR-0100).
pub fn shown(path: &Path) -> String {
    without_emails(
        &path
            .display()
            .to_string()
            .chars()
            .map(escaped)
            .collect::<String>(),
    )
}

/// A character as printed. Anything Rust would not print as is, such as a control character, a bidi control,
/// a zero-width character, a separator, or a combining mark, becomes an escape like `\u{202e}`. Quotes and
/// backslashes stay. Each character is judged alone, so the result does not depend on the text around it, or
/// on how a standard library version treats combining marks within a string.
pub fn escaped(c: char) -> String {
    if matches!(c, '"' | '\'' | '\\') {
        return c.to_string();
    }
    c.escape_debug().collect()
}

/// The newest format this binary reads; it reads format 1 too, until the demos repository moves (ADR-0019).
const FORMAT: i64 = 2;

/// One checked file, ready to apply: its business, and the email of its owner, which format 1 has none of.
pub struct Seed {
    pub path: PathBuf,
    pub tenant: NewTenant,
    pub owner: Option<Address>,
}

/// What one file holds once checked.
type Checked = (NewTenant, Option<Address>);

/// Read before the rest, so a newer file is reported as newer rather than as unknown fields.
#[derive(Deserialize)]
struct Version {
    format: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// Already checked through [`Version`].
    #[serde(rename = "format")]
    _format: i64,
    tenant: TenantFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TenantFile {
    slug: String,
    name: String,
    theme: ThemeFile,
    #[serde(default)]
    locations: Vec<LocationFile>,
    owner: Option<OwnerFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerFile {
    email: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    primary: String,
    accent: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocationFile {
    name: String,
    time_zone: String,
}

impl TenantFile {
    /// Converts into Tenancy's checked values. A location's error says which location, counting from 1.
    fn checked(&self) -> Result<NewTenant, String> {
        let theme = Theme {
            primary: Color::parse(&self.theme.primary).map_err(|error| error.to_string())?,
            accent: Color::parse(&self.theme.accent).map_err(|error| error.to_string())?,
        };
        let locations = self
            .locations
            .iter()
            .enumerate()
            .map(|(index, location)| {
                Location::new(&location.name, &location.time_zone)
                    .map_err(|error| format!("location {}: {error}", index + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let slug = Slug::parse(&self.slug).map_err(|error| error.to_string())?;
        NewTenant::new(slug, &self.name, theme, locations).map_err(|error| error.to_string())
    }
}

/// What a TOML error says about `text`: its line and column, and its message with any email written out, never the
/// source line TOML would quote, since a deploy's log may be public (ADR-0100).
fn toml_error(text: &str, error: &toml::de::Error) -> String {
    let message = without_emails(error.message());
    let Some(start) = error.span().map(|span| span.start) else {
        return message;
    };
    let before = text.get(..start).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count()
        + 1;
    format!("line {line}, column {column}: {message}")
}

/// Text with each word that holds an `@` written as `<email>`, so a message that quotes a value names no address.
fn without_emails(text: &str) -> String {
    text.split_inclusive(|c: char| c.is_whitespace() || matches!(c, '"' | '`' | '\'' | '/'))
        .map(|part| {
            let word = part.trim_end_matches(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '`' | '\'' | '/')
            });
            if word.contains('@') {
                part.replacen(word, "<email>", 1)
            } else {
                part.to_string()
            }
        })
        .collect()
}

/// Parses one file's text. Errors from TOML carry the line and column. Format 2 must name an owner, and format 1
/// may not.
fn parse(text: &str) -> Result<Checked, String> {
    let version: Version = toml::from_str(text).map_err(|error| toml_error(text, &error))?;
    let format = version.format;
    if format > FORMAT {
        return Err(format!(
            "format {format} is newer than this tetsu reads, which is {FORMAT}"
        ));
    }
    if format < 1 {
        return Err(format!("format {format} is not one tetsu has used"));
    }
    let file: File = toml::from_str(text).map_err(|error| toml_error(text, &error))?;
    let owner = match (format, &file.tenant.owner) {
        (1, None) => None,
        (1, Some(_)) => return Err("an owner needs format 2".into()),
        (_, None) => return Err("format 2 needs the business's [tenant.owner]".into()),
        (_, Some(owner)) => Some(
            Address::parse(owner.email.trim())
                .ok_or("the owner's email is not an email address")?,
        ),
    };
    Ok((file.tenant.checked()?, owner))
}

/// Reads and checks a file, or every `.toml` file at the top of a folder in name order, leaving out hidden
/// files. Every problem is reported, and nothing is returned unless every file passes.
pub fn read(path: &Path) -> Result<Vec<Seed>, String> {
    let mut seeds: Vec<Seed> = Vec::new();
    let mut problems = Vec::new();
    let mut slugs: HashMap<String, PathBuf> = HashMap::new();
    for file in files(path)? {
        let (tenant, owner) = match load(&file) {
            Ok(checked) => checked,
            Err(why) => {
                // TOML errors run over several lines, so indent the rest under the file they belong to.
                // A value the domain refuses is quoted in its error, so any email in it is written out too.
                let why = without_emails(why.trim_end()).replace('\n', "\n  ");
                problems.push(format!("{}: {why}", shown(&file)));
                continue;
            }
        };
        let slug = tenant.slug().as_str().to_string();
        if let Some(first) = slugs.get(&slug) {
            let (file, first) = (shown(&file), shown(first));
            problems.push(format!("{file}: slug {slug:?} is also in {first}"));
        } else {
            slugs.insert(slug, file.clone());
            seeds.push(Seed {
                path: file,
                tenant,
                owner,
            });
        }
    }
    if problems.is_empty() {
        Ok(seeds)
    } else {
        Err(problems.join("\n"))
    }
}

/// Reads only a regular file, so a device, a pipe, or a broken link fails rather than hanging or vanishing.
fn load(file: &Path) -> Result<Checked, String> {
    let metadata = std::fs::metadata(file).map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("not a regular file".into());
    }
    let text = std::fs::read_to_string(file).map_err(|error| error.to_string())?;
    parse(&text)
}

fn files(path: &Path) -> Result<Vec<PathBuf>, String> {
    if !path.is_dir() {
        return Ok(vec![path.to_path_buf()]);
    }
    let failed = |error: std::io::Error| format!("{}: {error}", shown(path));
    let mut files = Vec::new();
    for entry in std::fs::read_dir(path).map_err(failed)? {
        let file = entry.map_err(failed)?.path();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with(".toml") && !name.starts_with('.') {
            files.push(file);
        }
    }
    if files.is_empty() {
        return Err(format!("{}: no .toml files", shown(path)));
    }
    files.sort();
    Ok(files)
}

/// Creates each business with its owner, in order, through the composition root's use case (ADR-0100), passing a
/// line for each to `report`. A business whose slug exists is skipped, but gains the owner its file names if it has
/// none, so a rerun completes one a failure left without, and a removal its owner made stands. Lines name no email,
/// since a deploy's log may be public. A storage failure stops the run: what was done stays, and a rerun skips it.
pub async fn apply(
    tenants: &Tenants<impl TenantStore>,
    staff: &Accounts<impl StaffDirectory>,
    seeds: &[Seed],
    actor: &Actor,
    mut report: impl FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    for seed in seeds {
        let (slug, file) = (seed.tenant.slug().as_str(), shown(&seed.path));
        let failed =
            |error: &dyn std::fmt::Display| format!("could not create {slug} from {file}: {error}");
        let owner = seed.owner.as_ref();
        let owning =
            match business::create_with_owner(tenants, staff, &seed.tenant, owner, actor).await {
                Ok((_, owning)) => {
                    report(&format!("created {slug} from {file}"))?;
                    owning
                }
                Err(Failed::Tenancy(tetsu_tenancy::Error::SlugTaken)) => {
                    report(&format!("skipped {slug}: it already exists"))?;
                    existing(tenants, staff, seed, actor)
                        .await
                        .map_err(|error| failed(&error))?
                }
                Err(error) => return Err(failed(&error)),
            };
        if let Some(owning) = owning {
            report(&owned(slug, owning))?;
        }
    }
    Ok(())
}

/// The owner a seed's file names, made the owner of its business that exists, if the file names one.
async fn existing(
    tenants: &Tenants<impl TenantStore>,
    staff: &Accounts<impl StaffDirectory>,
    seed: &Seed,
    actor: &Actor,
) -> Result<Option<Owning>, Failed> {
    let Some(owner) = &seed.owner else {
        return Ok(None);
    };
    let business = tenants
        .resolve(&seed.tenant.slug().address())
        .await
        .map_err(Failed::Tenancy)?;
    staff
        .make_owner(
            tetsu_identity::BusinessId::new(business.id().get()),
            owner,
            actor,
        )
        .await
        .map(Some)
        .map_err(Failed::Identity)
}

/// What making a business's owner came to, as a line that names no email.
fn owned(slug: &str, owning: Owning) -> String {
    match owning {
        Owning::Made(staff) => format!("made staff member {} the owner of {slug}", staff.get()),
        Owning::Held(staff) => format!(
            "left {slug}'s owner as it was: staff member {} holds a role there already",
            staff.get()
        ),
        Owning::Owned => format!("left {slug}'s owners as they were: it has an owner already"),
        Owning::Disabled => format!("{slug} has no owner from its file: they are disabled"),
        Owning::Unjoined => format!(
            "{slug} has no owner from its file: they have not joined; invite them with \
             `tetsu staff invite {slug} <name> <email> --role owner`"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetsu_tenancy::{Error, Tenant};

    /// Staff over a database nothing answers at, which a seed with no owner never reaches.
    fn no_staff() -> Accounts<impl StaffDirectory> {
        let nowhere = tetsu_postgres::pool(&tetsu_postgres::Settings::from_values(
            "postgres://nobody@127.0.0.1:1/none",
            Some("disable"),
        ))
        .unwrap();
        tetsu_identity::postgres_staff_store(nowhere)
    }

    fn actor() -> Actor {
        Actor::parse("kurt@workstation").unwrap()
    }

    /// Refuses every write with one error, such as a lost database or a taken slug.
    struct Refuses(Error);

    impl TenantStore for Refuses {
        fn insert(&self, _: &NewTenant) -> impl Future<Output = Result<Tenant, Error>> + Send {
            std::future::ready(Err(self.0.clone()))
        }

        fn find_by_address(
            &self,
            _: &str,
        ) -> impl Future<Output = Result<Option<Tenant>, Error>> + Send {
            std::future::ready(Ok(None))
        }

        fn find_addresses_in_use(
            &self,
            _: &[String],
        ) -> impl Future<Output = Result<Vec<String>, Error>> + Send {
            std::future::ready(Err(self.0.clone()))
        }
        fn find_named(
            &self,
            _: &[i64],
        ) -> impl Future<Output = Result<Vec<tetsu_tenancy::Named>, Error>> + Send {
            std::future::ready(Err(self.0.clone()))
        }

        fn rename(
            &self,
            _: &str,
            _: &tetsu_tenancy::Slug,
        ) -> impl Future<Output = Result<bool, Error>> + Send {
            std::future::ready(Err(self.0.clone()))
        }
    }

    fn sample_seed() -> [Seed; 1] {
        let (tenant, owner) = parse(SAMPLE).unwrap();
        [Seed {
            path: PathBuf::from("demos/sample.toml"),
            tenant,
            owner,
        }]
    }

    #[tokio::test]
    async fn a_failed_write_names_the_tenant_not_a_fault_in_the_file() {
        let error = apply(
            &Tenants::new(Refuses(Error::Unavailable("connection closed".into()))),
            &no_staff(),
            &sample_seed(),
            &actor(),
            |_| Ok(()),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error,
            "could not create sample-studio from demos/sample.toml: temporarily unavailable: connection closed"
        );
    }

    /// A slug that is taken leads to the business at its address, and one not there fails rather than gaining an
    /// owner somewhere else.
    #[tokio::test]
    async fn a_taken_slug_with_no_business_at_its_address_fails() {
        let mut seeds = sample_seed();
        seeds[0].owner = Address::parse("ada@example.com");
        let error = apply(
            &Tenants::new(Refuses(Error::SlugTaken)),
            &no_staff(),
            &seeds,
            &actor(),
            |_| Ok(()),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error,
            "could not create sample-studio from demos/sample.toml: no tenant at that address"
        );
    }

    /// A report that cannot be written stops the run, after the business's line or after its owner's.
    #[tokio::test]
    async fn a_report_that_cannot_be_written_stops_the_run() {
        let database = tetsu_postgres::test_support::migrated_database(&[
            &tetsu_tenancy::Tenancy,
            &tetsu_identity::Identity,
        ])
        .await
        .unwrap();
        let pool = tetsu_postgres::pool(&database.as_app()).unwrap();
        let tenants = tetsu_tenancy::postgres_store(pool.clone());
        let staff = tetsu_identity::postgres_staff_store(pool);
        let mut seeds = Vec::from(sample_seed());
        let (other, _) = parse(&SAMPLE.replace("sample-studio", "other-studio")).unwrap();
        seeds.push(Seed {
            path: PathBuf::from("demos/other.toml"),
            tenant: other,
            owner: None,
        });
        // The business's line fails once it is created, then once it is skipped, with no owner to report after it;
        // then, with an owner, its owner's line fails.
        for (lines, owner) in [(0, None), (0, None), (1, Address::parse("ada@example.com"))] {
            seeds[0].owner = owner;
            let mut written = 0;
            let report = |_: &str| {
                written += 1;
                if written > lines {
                    Err("could not write output".to_string())
                } else {
                    Ok(())
                }
            };
            let error = apply(&tenants, &staff, &seeds, &actor(), report)
                .await
                .unwrap_err();
            assert_eq!(error, "could not write output");
            assert_eq!(written, lines + 1);
            assert_eq!(
                tenants.resolve("/other-studio").await.map(drop),
                Err(tetsu_tenancy::Error::NotFound),
                "the run stopped before the next business"
            );
        }
    }

    /// Identity's storage failing stops the run, whether the business was created now or existed, and the business
    /// created stays, so a rerun completes it.
    #[tokio::test]
    async fn identity_failing_stops_the_run_after_the_business() {
        let database = tetsu_postgres::test_support::migrated_database(&[&tetsu_tenancy::Tenancy])
            .await
            .unwrap();
        let tenants =
            tetsu_tenancy::postgres_store(tetsu_postgres::pool(&database.as_app()).unwrap());
        let mut seeds = sample_seed();
        seeds[0].owner = Address::parse("ada@example.com");
        // Created now, the business is not reported, as its owner's step failed; it exists, so the rerun skips it.
        for said in [0, 1] {
            let mut lines = Vec::new();
            let error = apply(&tenants, &no_staff(), &seeds, &actor(), |line| {
                lines.push(line.to_string());
                Ok(())
            })
            .await
            .unwrap_err();
            assert!(
                error.starts_with("could not create sample-studio from demos/sample.toml: "),
                "{error}"
            );
            assert_eq!(lines.len(), said, "{lines:?}");
            assert!(
                lines.iter().all(|line| line.starts_with("skipped")),
                "{lines:?}"
            );
            assert!(tenants.resolve("/sample-studio").await.is_ok());
        }
    }

    /// A path that holds an email is printed without it.
    #[test]
    fn a_path_is_shown_without_an_email() {
        assert_eq!(
            shown(Path::new("demos/ada@example.com.toml")),
            "demos/<email>"
        );
    }

    /// A file that TOML cannot read is reported by line, column, and message, never by the line itself, and a
    /// message that quotes a value names no email, since a deploy's log may be public.
    #[test]
    fn a_broken_file_is_reported_without_an_email() {
        let owned = SAMPLE.replace("format = 1", "format = 2") + "\n[tenant.owner]\n";
        for (broken, at) in [
            ("email = ada@example.com\n", "line 21, column 9: "),
            (
                "email = \"ada@example.com\"\nemail = \"ada@example.com\"\n",
                "line 22",
            ),
            ("email = \"ada@example.com\n", "line 21"),
        ] {
            let error = parse(&(owned.clone() + broken)).unwrap_err();
            assert!(error.starts_with(at), "{error}");
            assert!(!error.contains("ada@"), "{error}");
        }
        let file = tetsu_postgres::test_support::Scratch::file(
            "seed-slug.toml",
            &SAMPLE.replace("sample-studio", "ada@example.com"),
        )
        .unwrap();
        let error = read(&file).err().unwrap_or_default();
        assert!(error.contains("<email>"), "{error}");
        assert!(!error.contains("ada@"), "{error}");
        let string = SAMPLE.replace("format = 1", "format = 2") + "owner = \"ada@example.com\"\n";
        let error = parse(&string).unwrap_err();
        assert!(!error.contains("ada@"), "{error}");
        assert_eq!(
            without_emails("string \"ada@example.com\", expected `x@y` or 'a@b'"),
            "string \"<email>\", expected `<email>` or '<email>'"
        );
    }

    /// Each line names the business and the staff member, never an email, since a deploy's log may be public.
    #[test]
    fn what_came_of_an_owner_is_said_without_their_email() {
        let seven = tetsu_identity::AccountId::parse("7").unwrap();
        assert_eq!(
            owned("fern", Owning::Made(seven)),
            "made staff member 7 the owner of fern"
        );
        assert_eq!(
            owned("fern", Owning::Held(seven)),
            "left fern's owner as it was: staff member 7 holds a role there already"
        );
        assert_eq!(
            owned("fern", Owning::Owned),
            "left fern's owners as they were: it has an owner already"
        );
        assert_eq!(
            owned("fern", Owning::Disabled),
            "fern has no owner from its file: they are disabled"
        );
        assert_eq!(
            owned("fern", Owning::Unjoined),
            "fern has no owner from its file: they have not joined; invite them with \
             `tetsu staff invite fern <name> <email> --role owner`"
        );
    }

    /// Format 2 names the business's owner by email; format 1 names none, and may not.
    #[test]
    fn format_2_names_an_owner_and_format_1_none() {
        let text = SAMPLE.replace("format = 1", "format = 2")
            + "\n[tenant.owner]\nemail = \" ada@example.com \"\n";
        let (tenant, owner) = parse(&text).unwrap();
        assert_eq!(tenant.slug().as_str(), "sample-studio");
        assert_eq!(
            owner.map(|owner| owner.as_str().to_string()),
            Some("ada@example.com".into())
        );
        assert_eq!(parse(SAMPLE).unwrap().1, None);
        let early = SAMPLE.to_string() + "\n[tenant.owner]\nemail = \"ada@example.com\"\n";
        assert_eq!(parse(&early).unwrap_err(), "an owner needs format 2");
        let unowned = SAMPLE.replace("format = 1", "format = 2");
        assert_eq!(
            parse(&unowned).unwrap_err(),
            "format 2 needs the business's [tenant.owner]"
        );
        let bad = text.replace("ada@example.com", "not an address");
        assert_eq!(
            parse(&bad).unwrap_err(),
            "the owner's email is not an email address"
        );
        let extra = text.replace("email =", "name = \"Ada\"\nemail =");
        assert!(parse(&extra).unwrap_err().contains("unknown field `name`"));
    }

    const SAMPLE: &str = include_str!("../tests/fixtures/sample.toml");

    #[test]
    fn a_file_becomes_a_checked_tenant() {
        let (tenant, _) = parse(SAMPLE).unwrap();
        assert_eq!(tenant.slug().as_str(), "sample-studio");
        assert_eq!(tenant.name(), "Sample Studio");
        assert_eq!(tenant.theme().accent.as_str(), "#E5622B");
        let zones: Vec<_> = tenant.locations().iter().map(Location::time_zone).collect();
        assert_eq!(zones, ["America/Denver", "America/Phoenix"]);
    }

    #[test]
    fn locations_may_be_left_out() {
        let text = SAMPLE.split("[[tenant.locations]]").next().unwrap();
        assert_eq!(parse(text).unwrap().0.locations(), &[]);
    }

    #[test]
    fn the_format_is_checked_before_anything_else() {
        let newer = SAMPLE.replace("format = 1", "format = 3\nsomething_new = true");
        assert_eq!(
            parse(&newer).unwrap_err(),
            "format 3 is newer than this tetsu reads, which is 2"
        );
        let older = SAMPLE.replace("format = 1", "format = 0");
        assert_eq!(
            parse(&older).unwrap_err(),
            "format 0 is not one tetsu has used"
        );
        let missing = SAMPLE.replace("format = 1", "");
        assert!(
            parse(&missing)
                .unwrap_err()
                .contains("missing field `format`")
        );
    }

    #[test]
    fn unknown_and_duplicate_fields_fail_with_their_line() {
        let unknown = SAMPLE.replace("accent =", "acent =");
        let error = parse(&unknown).unwrap_err();
        assert!(error.contains("line 10"), "{error}");
        assert!(error.contains("unknown field `acent`"), "{error}");

        let duplicate = SAMPLE.replace("name = \"Sample Studio\"", "name = \"A\"\nname = \"B\"");
        assert!(parse(&duplicate).unwrap_err().contains("duplicate key"));
    }

    #[test]
    fn the_domain_decides_what_a_valid_value_is() {
        let cases = [
            (
                "\"sample-studio\"",
                "\"Sample Studio\"",
                "lowercase letters",
            ),
            ("\"#3A4250\"", "\"navy\"", "must be #RRGGBB"),
            (
                "\"America/Phoenix\"",
                "\" \"",
                "location 2: invalid: a location needs",
            ),
            ("\"Sample Studio\"", "\"\"", "a name must be"),
            // Postgres cannot store a NUL, so it must fail here, before anything is written.
            (
                "\"Sample Studio\"",
                "\"Bad\\u0000Name\"",
                "control characters",
            ),
        ];
        for (from, to, expected) in cases {
            let error = parse(&SAMPLE.replacen(from, to, 1)).unwrap_err();
            assert!(error.contains(expected), "{to}: {error}");
        }
    }
}
