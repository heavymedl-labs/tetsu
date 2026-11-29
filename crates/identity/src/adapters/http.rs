//! Identity's inbound HTTP adapter: each realm's pages at the root of its own host (ADR-0094), and the JSON endpoints their passkey script calls
//! (ADR-0048). Every state-changing request is checked through [`Origins::admit`], and once logged in through
//! [`Accounts::session_for_change`], so no other site can act through a logged-in browser.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use askama::Template;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use serde_json::{Value, json};

use crate::browser::{Change, ForChange, Logout, Origins, return_path};
use crate::domain::{
    Acceptance, Account, Actor, Answer, CODES_IN_SET, Ceremony, CodeSet, Device, Ending, Error,
    FailedCheck, HeldPasskey, ListedSession, RateLimit, Realm, Session, SessionId, SessionToken,
    TimeLeft,
};
use crate::passkeys::{RelyingParty, base64url};
use crate::ports::{BusinessNames, LoginStore, Post, StaffStore};
use crate::use_cases::{Accounts, invite_ended, joining_refused};
use tetsu_kernel::{Mailbox, Requester, Scheme};

/// A realm's pages and endpoints, at the root of the realm's own host (ADR-0094), so its pages, redirects, and
/// recorded routes name only its own. Each realm has one, kept whole here so a recorded route stays a fixed string.
struct Paths {
    /// The path the realm's pages sit below, which its forms and islands build their requests on: none at a host's
    /// root.
    base: &'static str,
    /// The realm's home, which sends its people to their Profile, as the account area is their home (ADR-0086).
    home: &'static str,
    /// The account (#156): who they are, and how they log in and where. Logging in lands on Profile.
    profile: &'static str,
    security: &'static str,
    /// The person's choices for how Tetsu looks on this device, now the color scheme (ADR-0095).
    preferences: &'static str,
    login: &'static str,
    login_begin: &'static str,
    login_finish: &'static str,
    join: &'static str,
    join_begin: &'static str,
    join_finish: &'static str,
    add_begin: &'static str,
    add_finish: &'static str,
    logout: &'static str,
    /// Ending the person's other sessions, one by its id or every one (ADR-0059).
    end_sessions: &'static str,
    /// How long the browser's session has left (GET), and staying logged in (POST), for the session island.
    session: &'static str,
    /// Any other path on the host, of one segment or more: a login for anyone logged out, and not found for anyone
    /// logged in. Two routes, since the router lets a business's pages, `/{segment}/settings/...` on staff's host
    /// (ADR-0096), sit beside a first segment's parameter but not beside a catch-all in its place.
    elsewhere: &'static str,
    elsewhere_deeper: &'static str,
}

/// Every realm's paths, the same on each realm's own host (ADR-0094). Staff's are the person's own, apart from any
/// business's (ADR-0089).
const REALM: Paths = Paths {
    base: "",
    home: "/",
    profile: "/settings/profile",
    security: "/settings/security",
    preferences: "/settings/preferences",
    login: "/login",
    login_begin: "/login/begin",
    login_finish: "/login/finish",
    join: "/join",
    join_begin: "/join/begin",
    join_finish: "/join/finish",
    add_begin: "/passkeys/begin",
    add_finish: "/passkeys/finish",
    logout: "/logout",
    end_sessions: "/sessions/end",
    session: "/session",
    elsewhere: "/{segment}",
    elsewhere_deeper: "/{segment}/{*rest}",
};

/// The admins' mailbox: email kept rather than sent (ADR-0074), a page only admins have.
const MAILBOX: &str = "/mailbox";

/// What a staff invite's link gives, which the join page reads before anyone acts on it (#111).
const STAFF_INVITATION: &str = "/join/invitation";
/// Logging in to accept a staff invite, in one step, for someone who has a passkey (ADR-0089).
const STAFF_ACCEPT_BEGIN: &str = "/join/accept/begin";
const STAFF_ACCEPT_FINISH: &str = "/join/accept/finish";

/// A realm's person's role, as its sidebar, menu, and Profile name it.
const fn role(realm: Realm) -> &'static str {
    match realm {
        Realm::Admin => "Admin",
        Realm::Staff => "Staff",
    }
}

/// The pages only a realm's Platform group has: the mailbox for admins, and none for staff (ADR-0084).
const fn platform_pages(realm: Realm) -> &'static [&'static str] {
    match realm {
        Realm::Admin => &[MAILBOX],
        Realm::Staff => &[],
    }
}

/// Whether a realm's sidebar has the Platform group, which only admins have (ADR-0084).
const fn platform(realm: Realm) -> bool {
    !platform_pages(realm).is_empty()
}

/// Where someone with no passkey in a realm turns, as its login page says.
const fn invite_hint(realm: Realm) -> &'static str {
    match realm {
        Realm::Admin => "Ask an admin for an invite.",
        Realm::Staff => "Ask the business's owner for an invite.",
    }
}

/// A session limit as the pages say it: in whole hours when it is some, and in minutes otherwise.
fn spoken(limit: Duration) -> String {
    let minutes = limit.as_secs() / 60;
    let (count, unit) = if minutes.is_multiple_of(60) {
        (minutes / 60, "hour")
    } else {
        (minutes, "minute")
    };
    if count == 1 {
        format!("1 {unit}")
    } else {
        format!("{count} {unit}s")
    }
}

/// Every realm's login page, on its own host, which the site's "Log in" leads to on staff's (ADR-0094).
pub const LOGIN: &str = REALM.login;

/// Every path Identity serves, in every realm, which the composition root checks each start with a name no tenant may
/// hold.
pub const PATHS: [&str; 26] = [
    REALM.home,
    REALM.profile,
    REALM.security,
    REALM.preferences,
    REALM.login,
    REALM.login_begin,
    REALM.login_finish,
    REALM.join,
    REALM.join_begin,
    REALM.join_finish,
    REALM.add_begin,
    REALM.add_finish,
    REALM.logout,
    REALM.end_sessions,
    REALM.session,
    REALM.elsewhere,
    REALM.elsewhere_deeper,
    MAILBOX,
    STAFF_INVITATION,
    STAFF_ACCEPT_BEGIN,
    STAFF_ACCEPT_FINISH,
    codes::CODES,
    codes::SAVE,
    address::ADDRESS,
    address::CONFIRM,
    address::REMOVE,
];

/// The admin pages' policy: the site's, with Tetsu's own script, its calls back to this origin, and forms
/// posted here allowed, and still no inline script or style (ADR-0029).
const POLICY: &str = "default-src 'none'; object-src 'none'; script-src 'self'; connect-src 'self'; \
                      style-src 'self'; font-src 'self'; img-src 'self'; base-uri 'none'; form-action 'self'; \
                      frame-ancestors 'none'";

/// The admin pages' referrer policy. Under the site's `no-referrer`, a browser sends `Origin: null` with a
/// posted form, such as logging out, which the origin check must refuse; `same-origin` sends the real origin, and a
/// referrer, to Tetsu alone and nothing to any other site (Fetch, "append a request `Origin` header").
const REFERRER: &str = "same-origin";

/// The largest body any endpoint reads. A passkey's answer is a few kilobytes; joining stores none over 8 KiB.
const LARGEST_BODY: usize = 64 * 1024;

/// What a refused request is told when nothing more may be said.
const REFUSED: &str = "this request was refused";
const LOGGED_OUT: &str = "you are logged out; log in again";
const UNAVAILABLE: &str = "logging in is unavailable. Try again in a minute";

/// What the pages need from the composition root: the relying party and the origins state-changing requests
/// must come from, whether its businesses are demos, the shared stylesheet's URL, the passkey script's, which every admin
/// page loads, the session script's, which a logged-in admin's pages load too, and the color scheme control's,
/// and where a failure is reported for the log (#27).
pub struct Web {
    pub party: RelyingParty,
    pub origins: Origins,
    pub demo: bool,
    pub stylesheet: &'static str,
    pub script: &'static str,
    pub session_script: &'static str,
    /// The color scheme control's script, which every admin page loads (ADR-0070).
    pub scheme_script: &'static str,
    /// The settings shell's menu script, which keeps focus where it shows (#156).
    pub menu_script: &'static str,
    /// The recovery codes page's script, which downloads, copies, and prints the codes it shows (ADR-0097).
    pub codes_script: &'static str,
    /// The messages Mail kept rather than sent, which the mailbox page shows (ADR-0074).
    pub mailbox: Arc<dyn Mailbox>,
    /// Sends the email a page asks for, such as an invite from a Team page (ADR-0096).
    pub post: Arc<dyn Post>,
    /// Businesses, which a staff invite's page names and a business's own pages find by slug.
    pub businesses: Arc<dyn BusinessNames>,
    /// The realm's own origin, which a link in an email the pages send points at.
    pub links: String,
    pub report: fn(&str),
}

#[derive(Template)]
#[template(path = "login.html")]
struct LoginPage<'a> {
    demo: bool,
    /// The realm's base path, which the page's island works below.
    base: &'static str,
    /// How long a session in the realm may sit idle, as the page says when one has ended.
    idle: String,
    /// Where someone with no passkey in the realm turns.
    hint: &'static str,
    stylesheet: &'static str,
    script: &'static str,
    /// The radio the color scheme control checks, from the visitor's cookie (ADR-0070).
    scheme: &'static str,
    /// The checked page a login returns to, or empty for the admin's own.
    next: &'a str,
    /// Whether the session ended on its own, which the page says.
    ended: bool,
}

#[derive(Template)]
#[template(path = "join.html")]
struct JoinPage {
    demo: bool,
    /// The realm's base path, which the page's island and its link to log in work below.
    base: &'static str,
    stylesheet: &'static str,
    script: &'static str,
    /// The radio the color scheme control checks, from the visitor's cookie (ADR-0070).
    scheme: &'static str,
    /// The element a staff join's island fills with what the invite gives, or none for admins, whose invites name no
    /// business (#111).
    invitation: &'static str,
    /// How long the realm's invites last, as the page says: an admin's an hour, and staff's seven days (#111).
    lasts: &'static str,
}

#[derive(Template)]
#[template(path = "account_profile.html")]
struct ProfilePage {
    shell: Shell,
    /// The admin's email address, if they have one.
    email: Option<String>,
}

#[derive(Template)]
#[template(path = "account_preferences.html")]
struct PreferencesPage {
    shell: Shell,
}

#[derive(Template)]
#[template(path = "account_security.html")]
struct SecurityPage {
    shell: Shell,
    user: String,
    credentials: String,
    passkeys: Vec<&'static str>,
    can_add: bool,
    fresh: bool,
    /// The admin's live sessions, the one asking first (ADR-0059).
    sessions: Vec<Shown>,
    /// A staff member's saved recovery codes, as the page's row says them; none for admins, who have none.
    codes: Option<CodesRow>,
    /// A staff member's notification address as the page's row says it, "None" for none; no row for admins.
    address: Option<String>,
}

/// A saved set of recovery codes as Security says it: how many are unused, and how long ago it was made.
struct CodesRow {
    left: String,
    made: String,
}

/// What every logged-in admin page holds (#148): the shared page's, and the admin the header names with the
/// form token its Log out posts. Each page's struct holds one and reads through it, so templates name its fields
/// directly.
struct Shell {
    demo: bool,
    stylesheet: &'static str,
    script: &'static str,
    scheme_script: &'static str,
    /// The radio the color scheme control checks, from the visitor's cookie (ADR-0070).
    scheme: &'static str,
    session_script: &'static str,
    menu_script: &'static str,
    /// The realm's base path, which the page's forms and islands work below.
    base: &'static str,
    /// The page the shell's wordmark and mark link to: Profile, the realm's home (ADR-0086), at its own address.
    home: &'static str,
    /// The realm's Profile, Security, Preferences, and logout paths, which its sidebar and menu link to.
    profile: &'static str,
    security: &'static str,
    preferences: &'static str,
    logout: &'static str,
    /// The person's role in the realm, or at the business whose page this is, as the sidebar, the menu, and Profile
    /// name it.
    role: &'static str,
    /// The business group the sidebar shows, for a staff member who may see a business's team (ADR-0096).
    business: Option<Group>,
    /// Whether the realm is the admins', whose sidebar has a Platform group no other realm has.
    admin: bool,
    /// How long a session in the realm lasts at most, as the session dialog says it.
    absolute: String,
    name: String,
    /// The admin's initials, which the header's menu button shows.
    initials: String,
    form: String,
    /// The page's own path, which the menu marks as current when it is the account's.
    here: String,
}

/// Who a logged-in page is for, as its shell names them: their name, the form token the page carries, and the
/// business group their sidebar shows, if any.
struct Person {
    name: String,
    form: String,
    group: Option<Group>,
    codes: Codes,
}

/// A person's recovery codes, as their pages read them: none needed in a realm without them, as admins', or the set
/// a staff member has, if any (ADR-0041, ADR-0097).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Codes {
    Unneeded,
    Held(Option<CodeSet>),
}

impl Codes {
    /// Whether the person must save a set before using their pages: a staff member with none saved.
    fn unsaved(self) -> bool {
        matches!(self, Self::Held(set) if !set.is_some_and(|set| set.saved))
    }

    /// The set a person has: a staff member's, if any, and none in a realm without codes.
    fn set(self) -> Option<CodeSet> {
        match self {
            Self::Held(set) => set,
            Self::Unneeded => None,
        }
    }
}

/// A business's group in the sidebar: the business's name, and its Team page (ADR-0096), with the person's other
/// businesses whose team they may see, last used first, which the sidebar's switcher links to (ADR-0098).
struct Group {
    name: String,
    team: String,
    others: Vec<Place>,
}

/// A business the switcher links to: its name, and its Team page, the one business page there is so far.
struct Place {
    name: String,
    team: String,
}

impl Group {
    /// The group of `places`, led by the first; none for no places.
    fn of(places: Vec<Place>) -> Option<Self> {
        let mut places = places.into_iter();
        let Place { name, team } = places.next()?;
        Some(Self {
            name,
            team,
            others: places.collect(),
        })
    }

    /// The same group led by the business whose Team page is `team`, the rest keeping their order; unchanged if it
    /// names none of them.
    fn led_by(self, team: &str) -> Self {
        let lead = Place {
            name: self.name,
            team: self.team,
        };
        let mut places: Vec<Place> = std::iter::once(lead).chain(self.others).collect();
        let at = places
            .iter()
            .position(|place| place.team == team)
            .unwrap_or(0);
        let Place { name, team } = places.remove(at);
        Self {
            name,
            team,
            others: places,
        }
    }
}

impl Shell {
    fn of<S: LoginStore>(web: &Web, headers: &HeaderMap, person: Person, here: &str) -> Self {
        let Person {
            name, form, group, ..
        } = person;
        let at = &REALM;
        Self {
            base: at.base,
            home: at.profile,
            profile: at.profile,
            security: at.security,
            preferences: at.preferences,
            logout: at.logout,
            role: role(S::REALM),
            business: group,
            admin: platform(S::REALM),
            absolute: spoken(S::REALM.limits().absolute),
            demo: web.demo,
            stylesheet: web.stylesheet,
            script: web.script,
            scheme_script: web.scheme_script,
            scheme: scheme_of(headers).as_str(),
            session_script: web.session_script,
            menu_script: web.menu_script,
            initials: initials(&name),
            name,
            form,
            here: here.to_string(),
        }
    }
}

/// Lets a page's template read its shell's fields as its own.
macro_rules! through_shell {
    ($($page:ty),+) => {$(
        impl std::ops::Deref for $page {
            type Target = Shell;
            fn deref(&self) -> &Shell {
                &self.shell
            }
        }
    )+};
}

through_shell!(ProfilePage, SecurityPage, PreferencesPage, MailboxPage);

mod address;
mod codes;
mod team;

/// A session as the admin's page lists it: its id, which ending it names, its device, whether that is a phone,
/// which its icon shows, and how long ago it started and was last used.
struct Shown {
    id: String,
    device: String,
    phone: bool,
    started: String,
    last_seen: String,
    presented: bool,
}

impl Shown {
    fn of(listed: ListedSession, now: SystemTime) -> Self {
        let device = listed
            .device
            .unwrap_or_else(|| "Unknown device".to_string());
        Self {
            id: listed.id.as_str().to_string(),
            phone: device.ends_with(" on iOS") || device.ends_with(" on Android"),
            device,
            started: ago(listed.started_at, now),
            last_seen: ago(listed.last_seen_at, now),
            presented: listed.presented,
        }
    }
}

#[derive(Template)]
#[template(path = "mailbox.html")]
struct MailboxPage {
    shell: Shell,
    messages: Vec<Kept>,
}

/// A kept message as the mailbox lists it.
struct Kept {
    recipient: String,
    subject: String,
    text: String,
    ago: String,
}

#[derive(Template)]
#[template(path = "not_found.html")]
struct NotFoundPage {
    demo: bool,
    stylesheet: &'static str,
    /// No "Log in" in the header on a realm's own host, where the person is at their realm's login already.
    login: Option<&'static str>,
    /// The radio the site footer's color scheme control checks, from the visitor's cookie (ADR-0070).
    scheme: &'static str,
}

#[derive(Template)]
#[template(path = "refused.html")]
struct RefusedPage {
    demo: bool,
    stylesheet: &'static str,
    /// None, as on the not-found page: the person is on their realm's own host.
    login: Option<&'static str>,
    /// The radio the site footer's color scheme control checks, from the visitor's cookie (ADR-0070).
    scheme: &'static str,
}

#[derive(Template)]
#[template(path = "unavailable.html")]
struct UnavailablePage {
    demo: bool,
    stylesheet: &'static str,
    /// None, as on the not-found page: the person is on their realm's own host.
    login: Option<&'static str>,
    /// The radio the site footer's color scheme control checks, from the visitor's cookie (ADR-0070).
    scheme: &'static str,
}

struct Served<S> {
    admins: Accounts<S>,
    web: Web,
    /// Finds the business group a person's sidebar shows on their own pages: staff's first business, and none for
    /// admins (ADR-0096).
    group: Grouping<S>,
    /// Finds a person's recovery codes: a staff member's set, and none needed for admins (ADR-0097).
    codes: Coding<S>,
    /// Finds the notification address a person's Security page names: a staff member's, if any, and no row for
    /// admins (ADR-0099).
    address: Addressing<S>,
}

/// What finding a person's notification address comes to: none for a realm without them, and otherwise the
/// confirmed address, if any; boxed as [`Grouped`] is.
type Addressed<'a> =
    Pin<Box<dyn Future<Output = Result<Option<Option<String>>, Error>> + Send + 'a>>;
type Addressing<S> = for<'a> fn(&'a Served<S>, &'a Session) -> Addressed<'a>;

/// The notification address of a realm whose people have none: no row.
fn no_address<'a, S>(_: &'a Served<S>, _: &'a Session) -> Addressed<'a> {
    Box::pin(std::future::ready(Ok(None)))
}

/// What finding a sidebar's business group comes to, boxed so [`Served`] can hold the finder as a plain function.
type Grouped<'a> = Pin<Box<dyn Future<Output = Result<Option<Group>, Error>> + Send + 'a>>;
type Grouping<S> = for<'a> fn(&'a Served<S>, &'a Session) -> Grouped<'a>;

/// The business group of a realm whose people work for no business: none.
fn no_group<'a, S>(_: &'a Served<S>, _: &'a Session) -> Grouped<'a> {
    Box::pin(std::future::ready(Ok(None)))
}

/// What finding a person's recovery codes comes to, boxed as [`Grouped`] is.
type Coded<'a> = Pin<Box<dyn Future<Output = Result<Codes, Error>> + Send + 'a>>;
type Coding<S> = for<'a> fn(&'a Served<S>, &'a Session) -> Coded<'a>;

/// The recovery codes of a realm whose people use none: none needed.
fn no_codes<'a, S>(_: &'a Served<S>, _: &'a Session) -> Coded<'a> {
    Box::pin(std::future::ready(Ok(Codes::Unneeded)))
}

type Shared<S> = State<Arc<Served<S>>>;

/// Identity's routes for a realm. They set no fallback, which is the site's alone (#90).
pub fn router<S>(admins: Accounts<S>, web: Web) -> Router
where
    S: LoginStore + Send + Sync + 'static,
{
    serve_routes(
        realm_routes::<S>(),
        Served {
            admins,
            web,
            group: no_group::<S>,
            codes: no_codes::<S>,
            address: no_address::<S>,
        },
    )
}

/// Staff's routes: the realm's, reading and logging in to accept an invite, and each business's Team page, which
/// only staff have (#111, ADR-0096).
pub fn staff_router<S>(staff: Accounts<S>, web: Web) -> Router
where
    S: StaffStore + Send + Sync + 'static,
{
    let routes = realm_routes::<S>()
        .route(STAFF_INVITATION, accepting_route::<S>(AcceptStep::Read))
        .route(STAFF_ACCEPT_BEGIN, accepting_route::<S>(AcceptStep::Begin))
        .route(
            STAFF_ACCEPT_FINISH,
            accepting_route::<S>(AcceptStep::Finish),
        );
    let served = Served {
        admins: staff,
        web,
        group: team::last_group::<S>,
        codes: codes::held::<S>,
        address: address::current::<S>,
    };
    let routes = team::routes(routes)
        .merge(codes::routes::<S>())
        .merge(address::routes::<S>());
    serve_routes(routes, served)
}

/// Routes, each with the body limit, over what they serve.
fn serve_routes<S: Send + Sync + 'static>(
    routes: Router<Arc<Served<S>>>,
    served: Served<S>,
) -> Router {
    routes
        .layer(DefaultBodyLimit::max(LARGEST_BODY))
        .with_state(Arc::new(served))
}

/// Every realm's routes.
fn realm_routes<S: LoginStore + Send + Sync + 'static>() -> Router<Arc<Served<S>>> {
    let routes = Router::new()
        .route(REALM.home, get(home::<S>))
        .route(REALM.profile, get(profile::<S>))
        .route(REALM.security, get(security::<S>))
        .route(REALM.preferences, get(preferences::<S>))
        .route(REALM.login, get(login_page::<S>))
        .route(REALM.login_begin, before_route::<S>(Before::BeginLogin))
        .route(REALM.login_finish, before_route::<S>(Before::FinishLogin))
        .route(REALM.join, get(join_page::<S>))
        .route(REALM.join_begin, before_route::<S>(Before::BeginJoin))
        .route(REALM.join_finish, before_route::<S>(Before::FinishJoin))
        .route(REALM.add_begin, logged_in_route::<S>(LoggedIn::BeginAdding))
        .route(
            REALM.add_finish,
            logged_in_route::<S>(LoggedIn::FinishAdding),
        )
        .route(REALM.logout, post(logout::<S>))
        .route(REALM.end_sessions, post(end_sessions::<S>))
        .route(
            REALM.session,
            get(time_left::<S>).merge(logged_in_route::<S>(LoggedIn::Stay)),
        )
        .route(REALM.elsewhere, get(elsewhere::<S>))
        .route(REALM.elsewhere_deeper, get(elsewhere::<S>));
    platform_pages(S::REALM)
        .iter()
        .fold(routes, |routes, path| routes.route(path, get(mailbox::<S>)))
}

fn before_route<S: LoginStore + Send + Sync + 'static>(
    step: Before,
) -> MethodRouter<Arc<Served<S>>> {
    step_route(step, before::<S>)
}

fn accepting_route<S: StaffStore + Send + Sync + 'static>(
    step: AcceptStep,
) -> MethodRouter<Arc<Served<S>>> {
    step_route(step, accepting::<S>)
}

/// A step's route: a post, handed its request and the step.
fn step_route<S, T, F, Fut>(step: T, run: F) -> MethodRouter<Arc<Served<S>>>
where
    S: Send + Sync + 'static,
    T: Copy + Send + Sync + 'static,
    F: Fn(Arc<Served<S>>, Requester, HeaderMap, Bytes, T) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Response, Refused>> + Send + 'static,
{
    post(
        move |State(served): Shared<S>,
              Extension(from): Extension<Requester>,
              headers: HeaderMap,
              body: Bytes| { run(served, from, headers, body, step) },
    )
}

fn logged_in_route<S: LoginStore + Send + Sync + 'static>(
    step: LoggedIn,
) -> MethodRouter<Arc<Served<S>>> {
    post(
        move |State(served): Shared<S>,
              Extension(from): Extension<Requester>,
              headers: HeaderMap,
              body: Bytes| { logged_in(served, from, headers, body, step) },
    )
}

/// The login page. An admin already logged in is sent on, to the checked page it would return to or their own,
/// since logging in again would only replace their session.
async fn login_page<S: LoginStore>(
    State(served): Shared<S>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let web = &served.web;
    let next = query(&uri, "next").and_then(|next| back_to(&REALM, next));
    match served.admins.session(cookies(&headers)).await {
        Ok(Some(_)) => see_other(next.unwrap_or(REALM.profile)),
        Ok(None) => {
            let ended = query(&uri, "ended") == Some("1");
            let mut shown = page(&LoginPage {
                demo: web.demo,
                base: REALM.base,
                idle: spoken(S::REALM.limits().idle),
                hint: invite_hint(S::REALM),
                stylesheet: web.stylesheet,
                script: web.script,
                scheme: scheme_of(&headers).as_str(),
                next: next.unwrap_or_default(),
                ended,
            });
            // A session that ended on its own leaves nothing of the pages behind either, as logging out does
            // (ASVS 14.3.1).
            if ended {
                shown
                    .headers_mut()
                    .insert(CLEAR_SITE_DATA, HeaderValue::from_static("\"cache\""));
            }
            shown
        }
        Err(error) => unavailable_page(web, &headers, "could not show the login page", &error),
    }
}

/// The join page. Its link's token travels in the address's fragment, which no browser sends, so it never
/// reaches a log; the script reads it, then clears it from the address bar.
async fn join_page<S: LoginStore>(State(served): Shared<S>, headers: HeaderMap) -> Response {
    let web = &served.web;
    page(&JoinPage {
        demo: web.demo,
        base: REALM.base,
        stylesheet: web.stylesheet,
        script: web.script,
        scheme: scheme_of(&headers).as_str(),
        invitation: invitation_of(S::REALM),
        lasts: invite_lasts(S::REALM),
    })
}

/// How long a realm's invites last, as its join page says.
const fn invite_lasts(realm: Realm) -> &'static str {
    match realm {
        Realm::Admin => "within the hour",
        Realm::Staff => "within seven days",
    }
}

/// The element a realm's join page names for its island to fill with what an invite gives: only staff's invites
/// name a business.
const fn invitation_of(realm: Realm) -> &'static str {
    match realm {
        Realm::Admin => "",
        Realm::Staff => "invitation",
    }
}

/// The realm's home, its host's root (ADR-0094): it sends a logged-in person to their Profile, as the account area is
/// their home (ADR-0086), and anyone else to log in.
async fn home<S: LoginStore>(State(served): Shared<S>, headers: HeaderMap) -> Response {
    match served.admins.session(cookies(&headers)).await {
        Ok(Some(_)) => see_other(REALM.profile),
        Ok(None) => see_other(REALM.login),
        Err(error) => unavailable_page(
            &served.web,
            &headers,
            "could not show an admin's page",
            &error,
        ),
    }
}

/// The admin's Profile (#156): their name, email address, and role. Anyone without a live session is sent to
/// log in, returning here after.
async fn profile<S: LoginStore>(State(served): Shared<S>, headers: HeaderMap) -> Response {
    let web = &served.web;
    let seen = seen(
        &served,
        &headers,
        REALM.profile,
        "could not show an admin's profile",
    );
    let (_, account, person) = match seen.await {
        Ok(viewer) => viewer,
        Err(answer) => return answer.into_response(),
    };
    page(&ProfilePage {
        email: account.email.map(|email| email.as_str().to_string()),
        shell: Shell::of::<S>(web, &headers, person, REALM.profile),
    })
}

/// The admin's Security (#156): their sessions and passkeys. Anyone without a live session is sent to log in,
/// returning here after.
async fn security<S: LoginStore>(State(served): Shared<S>, headers: HeaderMap) -> Response {
    let what = "could not show an admin's security";
    let viewer = match seen(&served, &headers, REALM.security, what).await {
        Ok(viewer) => viewer,
        Err(answer) => return answer.into_response(),
    };
    shown(&served, &headers, viewer)
        .await
        .unwrap_or_else(|error| unavailable_page(&served.web, &headers, what, &error))
}

/// A person's Preferences (ADR-0095): the color scheme on this device, which the page's control keeps in its cookie.
/// Anyone without a live session is sent to log in, returning here after.
async fn preferences<S: LoginStore>(State(served): Shared<S>, headers: HeaderMap) -> Response {
    let web = &served.web;
    let what = "could not show a person's preferences";
    let (_, _, person) = match seen(&served, &headers, REALM.preferences, what).await {
        Ok(viewer) => viewer,
        Err(answer) => return answer.into_response(),
    };
    page(&PreferencesPage {
        shell: Shell::of::<S>(web, &headers, person, REALM.preferences),
    })
}

/// The admins' mailbox. Anyone without a live session is sent to log in, returning here after.
async fn mailbox<S: LoginStore>(
    State(served): Shared<S>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let web = &served.web;
    let (_, _, person) =
        match seen(&served, &headers, uri.path(), "could not show the mailbox").await {
            Ok(viewer) => viewer,
            Err(answer) => return answer.into_response(),
        };
    let Ok(captured) = web.mailbox.captured().await else {
        let error = Error::Unavailable("mail's store failed; its log says why".into());
        return unavailable_page(web, &headers, "could not show the mailbox", &error);
    };
    let now = SystemTime::now();
    page(&MailboxPage {
        shell: Shell::of::<S>(web, &headers, person, MAILBOX),
        messages: captured
            .into_iter()
            .map(|message| Kept {
                ago: ago(message.at, now),
                recipient: message.recipient,
                subject: message.subject,
                text: message.text,
            })
            .collect(),
    })
}

/// The live session a page's request comes with, its account, and the person the page's shell names, with a form
/// token for the page to carry; none for a request with no live session, or whose admin was disabled since it was
/// checked.
async fn viewer<S: LoginStore>(
    served: &Served<S>,
    headers: &HeaderMap,
) -> Result<Option<(Session, Account, Person)>, Error> {
    let Some((session, form)) = viewing(served, headers).await? else {
        return Ok(None);
    };
    // A session found live names an enabled admin, so an account is missing only if they were disabled since.
    let account = served.admins.account(&session).await?;
    let group = (served.group)(served, &session).await?;
    let codes = (served.codes)(served, &session).await?;
    Ok(account.map(|account| {
        let person = Person {
            name: account.name.clone(),
            form,
            group,
            codes,
        };
        (session, account, person)
    }))
}

/// The viewer of one of a person's pages, or the answer the request gets instead: a login for anyone without a live
/// session, returning to `back` after, the codes page for a staff member with no saved codes (ADR-0097), and an
/// unavailable page, saying `what` failed, if storage fails.
async fn seen<S: LoginStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    back: &str,
    what: &str,
) -> Result<(Session, Account, Person), Refused> {
    match viewer(served, headers).await {
        Ok(Some(viewer)) if viewer.2.codes.unsaved() => Err(Refused::with(see_other(codes::CODES))),
        Ok(Some(viewer)) => Ok(viewer),
        Ok(None) => Err(Refused::with(see_other(&return_to(&REALM, back)))),
        Err(error) => Err(Refused::with(unavailable_page(
            &served.web,
            headers,
            what,
            &error,
        ))),
    }
}

/// A name's initials as the header's menu button shows them: the first letters of its first and last words, in
/// capitals, or one letter for a one-word name (#148).
pub(crate) fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next();
    let last = words.next_back();
    first
        .into_iter()
        .chain(last)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

/// How long ago `at` was, in the largest whole unit: just now, minutes, hours, or days.
fn ago(at: SystemTime, now: SystemTime) -> String {
    let minutes = now.duration_since(at).unwrap_or_default().as_secs() / 60;
    match minutes {
        0 => "just now".to_string(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        1440..2880 => "1 day ago".to_string(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// A path on a realm's host that Identity does not serve. Anyone without a live session is sent to log in, returning
/// here after, as at the realm's home, so its pages cannot be mapped from outside; someone logged in gets the
/// not-found page, as any wrong address does.
async fn elsewhere<S: LoginStore>(
    State(served): Shared<S>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let web = &served.web;
    match served.admins.session(cookies(&headers)).await {
        Ok(Some(_)) => (
            StatusCode::NOT_FOUND,
            page(&NotFoundPage {
                demo: web.demo,
                stylesheet: web.stylesheet,
                login: None,
                scheme: scheme_of(&headers).as_str(),
            }),
        )
            .into_response(),
        Ok(None) => see_other(&return_to(&REALM, uri.path())),
        Err(error) => unavailable_page(
            web,
            &headers,
            "could not answer an unknown admin path",
            &error,
        ),
    }
}

/// The live session a page's request comes with, which the request renews, and a form token for the page to carry;
/// none for a request with no live session.
async fn viewing<S: LoginStore>(
    served: &Served<S>,
    headers: &HeaderMap,
) -> Result<Option<(Session, String)>, Error> {
    let cookies = cookies(headers);
    let Some(token) = S::REALM
        .token_in(cookies.iter().copied())
        .and_then(SessionToken::parse)
    else {
        return Ok(None);
    };
    let Some(session) = served.admins.session(cookies.iter().copied()).await? else {
        return Ok(None);
    };
    token.form_token().map(|form| Some((session, form)))
}

async fn shown<S: LoginStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    viewer: (Session, Account, Person),
) -> Result<Response, Error> {
    let (session, account, person) = viewer;
    let sessions = served.admins.sessions(&session).await?;
    let address = (served.address)(served, &session)
        .await?
        .map(|email| email.unwrap_or_else(|| "None".to_string()));
    let web = &served.web;
    let now = SystemTime::now();
    let codes = person.codes.set().map(|set| CodesRow {
        left: format!("{} of {CODES_IN_SET} left", set.unused),
        made: format!("Made {}", ago(set.made_at, now)),
    });
    Ok(page(&SecurityPage {
        codes,
        address,
        user: base64url(&account.user_handle),
        credentials: account
            .passkeys
            .iter()
            .map(|passkey| base64url(&passkey.credential))
            .collect::<Vec<_>>()
            .join(" "),
        can_add: account.passkeys.len() < S::REALM.passkey_cap(),
        fresh: fresh(session.proven_at(), now),
        passkeys: account.passkeys.iter().map(described).collect(),
        sessions: sessions
            .into_iter()
            .map(|listed| Shown::of(listed, now))
            .collect(),
        shell: Shell::of::<S>(web, headers, person, REALM.security),
    }))
}

/// How long the browser's session has left, read without renewing it, for the session island's clock: only the
/// person's own requests renew a session (NIST SP 800-63B-4).
async fn time_left<S: LoginStore>(State(served): Shared<S>, headers: HeaderMap) -> Response {
    let left = served.admins.time_left(cookies(&headers)).await;
    answered(&served.web, left.map(left_json))
}

/// A session's time left as the island reads it, in whole seconds to each limit, or the answer to a session that
/// has ended.
fn left_json(left: Option<TimeLeft>) -> Response {
    left.map_or_else(
        || refusal(StatusCode::UNAUTHORIZED, LOGGED_OUT),
        |left| {
            json_out(
                StatusCode::OK,
                &json!({ "idle": left.idle, "absolute": left.absolute }),
            )
        },
    )
}

/// How long after logging in an admin may add a passkey, which the database decides (ADR-0048, `v5.0.0-7.5.1`).
/// The page uses it only to offer the button, or say why it does not.
const FRESH: Duration = Duration::from_mins(10);

/// Whether a session a passkey last proved at `proven` is recent enough at `now` to add a passkey: under ten minutes
/// since. A session never proven, as one joining began, never is (ADR-0069). A proof this server's clock puts in the
/// future counts as fresh, and the database refuses it if the clocks disagree.
pub(crate) fn fresh(proven: Option<SystemTime>, now: SystemTime) -> bool {
    proven.is_some_and(|proven| now.duration_since(proven).map_or(true, |age| age < FRESH))
}

/// How the admin's page lists a passkey: whether it is synced to their other devices, as the authenticator
/// last said.
fn described(passkey: &HeldPasskey) -> &'static str {
    if passkey.backup_state {
        "Synced passkey"
    } else {
        "Passkey on one device"
    }
}

/// A step of a ceremony before login, which has no session to check.
#[derive(Clone, Copy)]
enum Before {
    BeginLogin,
    FinishLogin,
    BeginJoin,
    FinishJoin,
}

/// A step a logged-in admin takes, with the page's form token.
#[derive(Clone, Copy)]
enum LoggedIn {
    BeginAdding,
    FinishAdding,
    /// Staying logged in: the checks for a change have renewed the session, so this says how long it has now.
    Stay,
}

impl Before {
    /// The path each step is served at in a realm, as a refusal's record names it.
    fn path(self, at: &Paths) -> &'static str {
        match self {
            Self::BeginLogin => at.login_begin,
            Self::FinishLogin => at.login_finish,
            Self::BeginJoin => at.join_begin,
            Self::FinishJoin => at.join_finish,
        }
    }

    /// The rate limit each step is held to (ADR-0072).
    fn limit(self) -> RateLimit {
        match self {
            Self::BeginLogin => RateLimit::LoginBegin,
            Self::FinishLogin => RateLimit::LoginFailure,
            Self::BeginJoin | Self::FinishJoin => RateLimit::Join,
        }
    }
}

impl LoggedIn {
    /// The path each step is served at in a realm, as a refusal's record names it.
    fn path(self, at: &Paths) -> &'static str {
        match self {
            Self::BeginAdding => at.add_begin,
            Self::FinishAdding => at.add_finish,
            Self::Stay => at.session,
        }
    }
}

/// Runs a step before login, once the request is admitted and its network has room under the step's rate limit,
/// and counts a login that fails against its network.
async fn before<S: LoginStore>(
    served: Arc<Served<S>>,
    from: Requester,
    headers: HeaderMap,
    body: Bytes,
    step: Before,
) -> Result<Response, Refused> {
    let asked = Asked {
        served: &served,
        from: &from,
        headers: &headers,
    };
    let at = (step.path(&REALM), step.limit());
    held_to(asked, &body, at, async |sent| {
        stepped(&served, &headers, sent, step).await
    })
    .await
}

/// A request to a step taken before logging in: what serves it, its network, and its headers.
#[derive(Clone, Copy)]
struct Asked<'a, S> {
    served: &'a Served<S>,
    from: &'a Requester,
    headers: &'a HeaderMap,
}

/// Runs a step taken before logging in, at its path and held to its limit, once its request passes the origin check
/// and the limit admits it. A refused login counts against the network's failures (ADR-0072).
async fn held_to<S: LoginStore>(
    asked: Asked<'_, S>,
    body: &Bytes,
    at: (&'static str, RateLimit),
    run: impl AsyncFnOnce(&Value) -> Result<Response, Error>,
) -> Result<Response, Refused> {
    let (path, limit) = at;
    let sent = admitted(asked.served, asked.from, asked.headers, body, path).await?;
    let admins = &asked.served.admins;
    let result = match admins.admit(limit, asked.from).await {
        Ok(()) => run(&sent).await,
        Err(refused) => Err(refused),
    };
    let result = match result {
        Err(Error::Invalid(why)) if limit == RateLimit::LoginFailure => admins
            .failed(asked.from)
            .await
            .and(Err(Error::Invalid(why))),
        other => other,
    };
    Ok(answered(&asked.served.web, result))
}

/// Staff's steps for an invite to someone who has a passkey: reading what it gives, then logging in to accept it.
#[derive(Clone, Copy)]
enum AcceptStep {
    Read,
    Begin,
    Finish,
}

impl AcceptStep {
    /// Each step's path, and the limit it is held to (ADR-0072). Reading an invite is held as starting a login is,
    /// both reading only, so a page reloaded or a join that reads first spends none of a network's join room.
    const fn at(self) -> (&'static str, RateLimit) {
        match self {
            Self::Read => (STAFF_INVITATION, RateLimit::LoginBegin),
            Self::Begin => (STAFF_ACCEPT_BEGIN, RateLimit::LoginBegin),
            Self::Finish => (STAFF_ACCEPT_FINISH, RateLimit::LoginFailure),
        }
    }
}

async fn accepting<S: StaffStore>(
    served: Arc<Served<S>>,
    from: Requester,
    headers: HeaderMap,
    body: Bytes,
    step: AcceptStep,
) -> Result<Response, Refused> {
    let asked = Asked {
        served: &served,
        from: &from,
        headers: &headers,
    };
    held_to(asked, &body, step.at(), async |sent| {
        accepted(&served, &headers, sent, step).await
    })
    .await
}

/// Reads what an invite gives, with its business by name, or begins or finishes logging in to accept it.
async fn accepted<S: StaffStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    sent: &Value,
    step: AcceptStep,
) -> Result<Response, Error> {
    let (web, staff) = (&served.web, &served.admins);
    let link = sent["link"].as_str().unwrap_or_default();
    match step {
        AcceptStep::Read => {
            let invitation = staff
                .invitation(link)
                .await?
                .ok_or_else(|| joining_refused(Realm::Staff))?;
            let business = web.businesses.found(invitation.business).await?;
            let read = json!({
                "business": business.map(|business| business.name),
                "role": invitation.role.invited_as(),
                "joined": invitation.joined,
            });
            Ok(json_out(StatusCode::OK, &read))
        }
        AcceptStep::Begin => staff
            .begin_login(&web.party)
            .await
            .map(|begun| begun_json(&begun)),
        AcceptStep::Finish => {
            let (ceremony, response) = answer_in(sent);
            let answer = Answer {
                ceremony,
                response: &response,
            };
            let actor = browser(S::REALM, headers, None);
            let (token, accepted) = staff
                .log_in_to_accept(
                    &web.party,
                    crate::domain::Accepting { answer, link },
                    &cookies(headers),
                    &actor,
                )
                .await?;
            Ok(accepted_at(&token, accepted))
        }
    }
}

/// What logging in to accept answers: the Profile once the role is held, and otherwise why not. The person is logged
/// in either way, so the session's cookie is set either way.
fn accepted_at(token: &SessionToken, accepted: Acceptance) -> Response {
    let why = match accepted {
        Acceptance::Accepted | Acceptance::Member => {
            return logged_in_at(Realm::Staff, token, REALM.profile);
        }
        Acceptance::Expired => invite_ended(Realm::Staff),
        Acceptance::Other => {
            "this invite is for another account. Log in with the passkey of the account it was \
                              sent to"
                .to_string()
        }
        Acceptance::LoggedOut | Acceptance::Disabled | Acceptance::Stale => {
            "this invite couldn't be accepted. Try again".to_string()
        }
    };
    let cookie = Realm::Staff.session_cookie(token);
    (
        [(header::SET_COOKIE, cookie)],
        refusal(StatusCode::BAD_REQUEST, &why),
    )
        .into_response()
}

/// Begins or finishes logging in or joining.
async fn stepped<S: LoginStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    sent: &Value,
    step: Before,
) -> Result<Response, Error> {
    let (web, admins) = (&served.web, &served.admins);
    let (ceremony, response) = answer_in(sent);
    let answer = Answer {
        ceremony,
        response: &response,
    };
    let actor = browser(S::REALM, headers, None);
    match step {
        Before::BeginLogin => admins
            .begin_login(&web.party)
            .await
            .map(|begun| begun_json(&begun)),
        Before::FinishLogin => admins
            .finish_login(&web.party, answer, &cookies(headers), &actor)
            .await
            .map(|token| {
                let to = sent["next"].as_str().and_then(|next| back_to(&REALM, next));
                logged_in_at(S::REALM, &token, to.unwrap_or(REALM.profile))
            }),
        Before::BeginJoin => admins
            .begin_join(&web.party, sent["link"].as_str().unwrap_or_default())
            .await
            .map(|begun| begun_json(&begun)),
        // Joining logs the admin in, with a session that rests on the link and is never fresh (ADR-0069).
        Before::FinishJoin => admins
            .finish_join(&web.party, answer, &cookies(headers), &actor)
            .await
            .map(|(_, token)| logged_in_at(S::REALM, &token, REALM.profile)),
    }
}

/// Runs a logged-in admin's step, once the request has passed the checks for a change, which renew the session:
/// begins or finishes adding a passkey, or stays logged in.
async fn logged_in<S: LoginStore>(
    served: Arc<Served<S>>,
    from: Requester,
    headers: HeaderMap,
    body: Bytes,
    step: LoggedIn,
) -> Result<Response, Refused> {
    // The origin before the body, so another site's form, which a browser sends without asking, is recorded as one.
    let sent = admitted(&served, &from, &headers, &body, step.path(&REALM)).await?;
    let checked = acting(&served, &from, &headers, &sent, step.path(&REALM)).await?;
    let (web, admins) = (&served.web, &served.admins);
    let answered_with = match step {
        LoggedIn::BeginAdding => admins
            .begin_adding_passkey(&web.party, &checked)
            .await
            .map(|begun| begun_json(&begun)),
        LoggedIn::FinishAdding => {
            let (ceremony, response) = answer_in(&sent);
            let answer = Answer {
                ceremony,
                response: &response,
            };
            let actor = browser(S::REALM, &headers, Some(checked.session().admin()));
            admins
                .finish_adding_passkey(&web.party, &checked, answer, &actor)
                .await
                .map(|()| next(REALM.security))
        }
        LoggedIn::Stay => admins.time_left(cookies(&headers)).await.map(left_json),
    };
    Ok(answered(web, answered_with))
}

/// Logs out from the admin's page's form, with its form token, and sends the browser to log in with its
/// cookie cleared, whether or not the session was still live, returning after to the checked page the form's address
/// names, as the session dialog's "Log in again" does. A form posts and shows pages, so a logout refused or failed
/// gets a page saying so, never a bare status or JSON.
async fn logout<S: LoginStore>(
    State(served): Shared<S>,
    Extension(from): Extension<Requester>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Response {
    let change = change(&headers, field(&body, "form").unwrap_or_default());
    match served
        .admins
        .end_session(
            &served.web.origins,
            &change,
            &browser(S::REALM, &headers, None),
        )
        .await
    {
        Ok(Logout::Refused(check)) => {
            refused_form(&served, &from, &headers, REALM.logout, check).await
        }
        // The browser also drops what it cached of the pages, so Back shows none of them. Only the cache: clearing
        // cookies would end every other cookie the host keeps, such as the color scheme.
        Ok(Logout::Ended | Logout::NothingToEnd) => (
            [
                (header::SET_COOKIE, S::REALM.cleared_cookie()),
                (CLEAR_SITE_DATA, "\"cache\"".to_string()),
            ],
            see_other(&return_to(&REALM, query(&uri, "next").unwrap_or_default())),
        )
            .into_response(),
        Err(error) => unavailable_page(&served.web, &headers, "could not log an admin out", &error),
    }
}

/// A page that says logging in is unavailable just now, for a request a person made by following a link or posting
/// a form, with the detail logged, never shown.
fn unavailable_page(web: &Web, headers: &HeaderMap, what: &str, error: &Error) -> Response {
    (web.report)(&format!("identity: {what}: {error}"));
    let unavailable = UnavailablePage {
        demo: web.demo,
        stylesheet: web.stylesheet,
        login: None,
        scheme: scheme_of(headers).as_str(),
    };
    (StatusCode::SERVICE_UNAVAILABLE, page(&unavailable)).into_response()
}

/// A field of a posted form, as sent: the fields Identity's forms carry, a form token and a session id, need no
/// decoding, so one that would is refused where it is checked.
fn field<'a>(body: &'a [u8], name: &str) -> Option<&'a str> {
    std::str::from_utf8(body).ok()?.split('&').find_map(|pair| {
        pair.split_once('=')
            .filter(|(key, _)| *key == name)
            .map(|(_, value)| value)
    })
}

/// The sentence a page's table gives the word its form returned with; none for a word no form of it returns.
fn said_in(table: &[(&str, &'static str)], said: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(word, _)| *word == said)
        .map(|(_, sentence)| *sentence)
}

/// Posts `message` through the pages' mail, if it could be written, and says the word for what came of it: `sent`,
/// `withheld` for one Mail neither sent nor kept, such as to an address off its allowlist, and `unsent` for one that
/// could not be written or posted.
async fn posted(
    web: &Web,
    message: Option<tetsu_kernel::Message>,
    withheld: &'static str,
) -> &'static str {
    let Some(message) = message else {
        return "unsent";
    };
    match web.post.post(&message).await {
        Ok(tetsu_kernel::Delivery::Withheld) => withheld,
        Ok(_) => "sent",
        Err(_) => "unsent",
    }
}

/// A field of a posted form as a person typed it, such as a name or an email: decoded as a form encodes it, with `+`
/// for a space; none for a field not sent, or not text once decoded.
fn typed(body: &[u8], name: &str) -> Option<String> {
    let raw = field(body, name)?;
    tetsu_kernel::percent_decoded(&raw.replace('+', " "))
}

/// Ends one of the admin's other sessions, the one the form names, or every other one when it names none
/// (ADR-0059, `v5.0.0-7.5.2`), then returns to their page, which lists what is left, and says there why a session
/// not proven within ten minutes ended none. Its checks are logging out's: a request from elsewhere, without its
/// session's form token, or naming a session in no form an id takes is refused, and one whose session has ended goes
/// to log in.
async fn end_sessions<S: LoginStore>(
    State(served): Shared<S>,
    Extension(from): Extension<Requester>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let web = &served.web;
    let change = change(&headers, field(&body, "form").unwrap_or_default());
    let only = match field(&body, "session") {
        None => None,
        Some(text) => {
            // A request that fails a check is recorded as failing that one, and only one that passes them all as
            // naming no session id.
            let Some(id) = SessionId::parse(text) else {
                let check = change
                    .verified(S::REALM, &web.origins)
                    .err()
                    .unwrap_or(FailedCheck::Field);
                return refused_form(&served, &from, &headers, REALM.end_sessions, check).await;
            };
            Some(id)
        }
    };
    let device = Device::from_user_agent(text(&headers, &header::USER_AGENT));
    match served
        .admins
        .end_others(&web.origins, &change, only.as_ref(), device)
        .await
    {
        Ok(Ending::Ended(_) | Ending::NotFresh) => see_other(REALM.security),
        Ok(Ending::NoSession) => see_other(REALM.login),
        Ok(Ending::Refused(check)) => {
            refused_form(&served, &from, &headers, REALM.end_sessions, check).await
        }
        Err(error) => unavailable_page(web, &headers, "could not end an admin's sessions", &error),
    }
}

/// The session a change in `headers`, carrying the form token `form`, is checked in (ADR-0059, `v5.0.0-3.5.1`).
async fn checking<S: LoginStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    form: &str,
) -> Result<ForChange, Error> {
    let change = change(headers, form);
    served
        .admins
        .session_for_change(&served.web.origins, &change)
        .await
}

/// A posted page form: where it came from, its headers, and its body.
#[derive(Clone, Copy)]
struct Posted<'a> {
    from: &'a Requester,
    headers: &'a HeaderMap,
    body: &'a [u8],
}

/// How a page's form is answered when it cannot act: the route a refused one is recorded under, the page someone
/// logged out returns to after logging in, and what failed, for the log, when storage does.
struct FormRoute<'a> {
    route: &'static str,
    back: &'a str,
    what: &'static str,
    /// Whether the form is refused to a staff member with no saved codes, who is sent to save them first, as a
    /// business's changes are; the codes page's own forms are not (ADR-0097).
    gated: bool,
}

/// The session a page's form acts in, checked as every change is, or the answer the form gets instead: a request
/// from elsewhere or without its session's form token is refused, one whose session has ended goes to log in, and
/// one storage cannot check is unavailable.
async fn form_session<S: LoginStore>(
    served: &Served<S>,
    posted: &Posted<'_>,
    at: &FormRoute<'_>,
) -> Result<crate::CheckedSession, Refused> {
    let Posted {
        from,
        headers,
        body,
    } = *posted;
    let form = field(body, "form").unwrap_or_default();
    match checking(served, headers, form).await {
        Ok(ForChange::Acting(checked)) if at.gated => {
            saved_first(served, headers, checked, at.what).await
        }
        Ok(ForChange::Acting(checked)) => Ok(checked),
        Ok(ForChange::NoSession) => Err(Refused::with(see_other(&return_to(&REALM, at.back)))),
        Ok(ForChange::Refused(check)) => Err(Refused::with(
            refused_form(served, from, headers, at.route, check).await,
        )),
        Err(error) => Err(Refused::with(unavailable_page(
            &served.web,
            headers,
            at.what,
            &error,
        ))),
    }
}

/// What answering a page's form comes to, boxed so a step can name its answer as a plain method.
type Answering<'a> = Pin<Box<dyn Future<Output = Response> + Send + 'a>>;

/// One form of a staff member's own pages, such as making codes: where it posts, how it is checked, and how it is
/// answered once checked.
trait FormStep<S>: Copy + Send + Sync + 'static {
    /// The form's route, the page it returns to, and how it is checked.
    fn at(self) -> FormRoute<'static>;

    /// The answer to the form, for the checked session it came with.
    fn answer<'a>(
        self,
        served: &'a Served<S>,
        form: &'a Posted<'a>,
        session: &'a Session,
    ) -> Answering<'a>;
}

/// The route of a form `step` names: checked as every change is, so a request from elsewhere or without its
/// session's form token is refused, one whose session has ended goes to log in, and one storage cannot check is
/// unavailable; then answered as the step says.
fn form_route<S, T>(step: T) -> MethodRouter<Arc<Served<S>>>
where
    S: LoginStore + Send + Sync + 'static,
    T: FormStep<S>,
{
    post(
        move |State(served): Shared<S>,
              Extension(from): Extension<Requester>,
              headers: HeaderMap,
              body: Bytes| async move {
            let form = Posted {
                from: &from,
                headers: &headers,
                body: &body,
            };
            match form_session(&served, &form, &step.at()).await {
                Ok(checked) => step.answer(&served, &form, checked.session()).await,
                Err(answer) => answer.into_response(),
            }
        },
    )
}

/// A checked session, for a staff member who has saved codes; one who has not is sent to save them (ADR-0097).
async fn saved_first<S: LoginStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    checked: crate::CheckedSession,
    what: &'static str,
) -> Result<crate::CheckedSession, Refused> {
    match (served.codes)(served, checked.session()).await {
        Ok(codes) if codes.unsaved() => Err(Refused::with(see_other(codes::CODES))),
        Ok(_) => Ok(checked),
        Err(error) => Err(Refused::with(unavailable_page(
            &served.web,
            headers,
            what,
            &error,
        ))),
    }
}

/// Records a form a check refused (#152), then the page it gets: forbidden, or unavailable if the record could not
/// be made.
async fn refused_form<S: LoginStore>(
    served: &Served<S>,
    from: &Requester,
    headers: &HeaderMap,
    route: &'static str,
    check: FailedCheck,
) -> Response {
    match record_refused(served, from, headers, route, check).await {
        Ok(()) => refused_page(&served.web, headers),
        Err(error) => unavailable_page(
            &served.web,
            headers,
            "could not record a refused request",
            &error,
        ),
    }
}

/// The page a refused form gets, forbidden (`v5.0.0-3.5.1`).
fn refused_page(web: &Web, headers: &HeaderMap) -> Response {
    let refused = RefusedPage {
        demo: web.demo,
        stylesheet: web.stylesheet,
        login: None,
        scheme: scheme_of(headers).as_str(),
    };
    (StatusCode::FORBIDDEN, page(&refused)).into_response()
}

/// The live session a logged-in request acts for, or the answer it gets instead: forbidden when it comes from
/// elsewhere or without its session's form token, and unauthorized when its session has ended.
async fn acting<S: LoginStore>(
    served: &Served<S>,
    from: &Requester,
    headers: &HeaderMap,
    sent: &Value,
    route: &'static str,
) -> Result<crate::CheckedSession, Refused> {
    match checking(served, headers, sent["form"].as_str().unwrap_or_default()).await {
        Ok(ForChange::Acting(checked)) => Ok(checked),
        Ok(ForChange::NoSession) => {
            Err(Refused::with(refusal(StatusCode::UNAUTHORIZED, LOGGED_OUT)))
        }
        Ok(ForChange::Refused(check)) => {
            Err(refused_json(served, from, headers, route, check).await)
        }
        Err(error) => Err(Refused::with(unavailable(&served.web, &error))),
    }
}

/// A request before login, which has no session to check: its JSON, if it comes from one of the realm's
/// origins and says so in both ways a browser can (ADR-0059), or the answer it gets instead.
async fn admitted<S: LoginStore>(
    served: &Served<S>,
    from: &Requester,
    headers: &HeaderMap,
    body: &Bytes,
    route: &'static str,
) -> Result<Value, Refused> {
    let origin = text(headers, &header::ORIGIN);
    let site = fetch_site(headers);
    if served.web.origins.admit(origin, site) {
        json_in(headers, body)
    } else {
        Err(refused_json(served, from, headers, route, FailedCheck::Origin).await)
    }
}

/// Records a request a check refused (#152), then the answer a script gets: forbidden, or unavailable if the record
/// could not be made.
async fn refused_json<S: LoginStore>(
    served: &Served<S>,
    from: &Requester,
    headers: &HeaderMap,
    route: &'static str,
    check: FailedCheck,
) -> Refused {
    match record_refused(served, from, headers, route, check).await {
        Ok(()) => Refused::with(refusal(StatusCode::FORBIDDEN, REFUSED)),
        Err(error) => Refused::with(unavailable(&served.web, &error)),
    }
}

/// Records a request a check refused, naming the device it came from.
async fn record_refused<S: LoginStore>(
    served: &Served<S>,
    from: &Requester,
    headers: &HeaderMap,
    route: &'static str,
    check: FailedCheck,
) -> Result<(), Error> {
    let actor = browser(S::REALM, headers, None);
    served.admins.refused(from, route, check, &actor).await
}

/// The answer a request gets when a check refuses it before its use case runs. Boxed, since a response is large and
/// most requests pass.
struct Refused(Box<Response>);

impl Refused {
    fn with(response: Response) -> Self {
        Self(Box::new(response))
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        *self.0
    }
}

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");
const CLEAR_SITE_DATA: HeaderName = HeaderName::from_static("clear-site-data");

/// The request's `Sec-Fetch-Site`, if sent. One sent but not readable as text counts as an empty value, which no
/// check admits, never as one not sent, so a mangled header cannot stand in for an older browser's silence.
fn fetch_site(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(SEC_FETCH_SITE)
        .map(|value| value.to_str().unwrap_or_default())
}

/// The JSON object a request sends, if it says it sends JSON. Anything else is refused before it is read: a form
/// or plain text, which a page on another site can send without asking, is unsupported.
fn json_in(headers: &HeaderMap, body: &Bytes) -> Result<Value, Refused> {
    let is_json = text(headers, &header::CONTENT_TYPE).is_some_and(|kind| {
        kind.split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
    });
    if !is_json {
        return Err(Refused::with(refusal(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "send JSON",
        )));
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| Refused::with(refusal(StatusCode::BAD_REQUEST, REFUSED)))
}

/// A ceremony's token and the browser's answer, as text, from what a request sent. Missing or of the wrong kind,
/// each reads as text the use case refuses, so every such answer gets that ceremony's one refusal.
fn answer_in(sent: &Value) -> (&str, String) {
    (
        sent["ceremony"].as_str().unwrap_or_default(),
        sent["response"].to_string(),
    )
}

/// A begun ceremony as the script reads it: the token to send back, and the options to hand the browser.
fn begun_json(ceremony: &Ceremony) -> Response {
    let options = serde_json::from_str::<Value>(&ceremony.options).unwrap_or_default();
    json_out(
        StatusCode::OK,
        &json!({"ceremony": ceremony.token.to_text(), "options": options}),
    )
}

/// A session's cookie for the browser, and where the script sends it next.
fn logged_in_at(realm: Realm, token: &SessionToken, path: &str) -> Response {
    let cookie = realm.session_cookie(token);
    ([(header::SET_COOKIE, cookie)], next(path)).into_response()
}

/// Where the script sends the browser once a ceremony is done.
fn next(path: &str) -> Response {
    json_out(StatusCode::OK, &json!({ "next": path }))
}

/// A use case's answer: its response, its one refusal, or unavailable when the server failed, which is logged
/// through `report`, and told to the browser only in general.
fn answered(web: &Web, result: Result<Response, Error>) -> Response {
    match result {
        Ok(response) => response,
        Err(Error::Invalid(why)) => refusal(StatusCode::BAD_REQUEST, &why),
        Err(Error::Limited(wait)) => limited(wait),
        Err(error) => unavailable(web, &error),
    }
}

/// A refusal by a rate limit, which says when to try again and never which limit it was (ADR-0072).
pub(crate) fn limited(wait: Duration) -> Response {
    let seconds = wait.as_secs().max(1);
    let minutes = seconds.div_ceil(60);
    let when = if minutes == 1 {
        "a minute".to_string()
    } else {
        format!("{minutes} minutes")
    };
    let why = format!("too many tries from your network. Try again in {when}");
    let mut response = refusal(StatusCode::TOO_MANY_REQUESTS, &why);
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    response
}

fn unavailable(web: &Web, error: &Error) -> Response {
    (web.report)(&format!("identity: a passkey request failed: {error}"));
    refusal(StatusCode::SERVICE_UNAVAILABLE, UNAVAILABLE)
}

fn refusal(status: StatusCode, why: &str) -> Response {
    json_out(status, &json!({ "error": why }))
}

/// JSON no cache keeps, since it may carry a ceremony's token or set a session.
fn json_out(status: StatusCode, body: &Value) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "application/json"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (status, headers, body.to_string()).into_response()
}

/// Renders an admin page, under the admin pages' policy, kept by no cache, since it may carry a form token.
/// A compiled template fails only if writing fails, so a failure gets a bare unavailable status rather than half a
/// page.
fn page(page: &impl Template) -> Response {
    let body = page.render().or(Err(StatusCode::SERVICE_UNAVAILABLE));
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CACHE_CONTROL, "no-store"),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::REFERRER_POLICY, REFERRER),
    ];
    (headers, body).into_response()
}

fn see_other(path: &str) -> Response {
    (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, path.to_string())],
    )
        .into_response()
}

/// The login page, asked to return to `path` when that is a page a login may return to other than the realm's own
/// or Profile, where a login goes anyway.
fn return_to(at: &Paths, path: &str) -> String {
    back_to(at, path)
        .filter(|path| *path != at.profile)
        .map_or_else(
            || at.login.to_string(),
            |path| format!("{}?next={path}", at.login),
        )
}

/// The realm's page a login may return to, once [`return_path`] checks it: never the login or join page itself,
/// which would send a logged-in person back where they started, nor the home, which would only send them on to
/// Profile, where a login goes anyway, in one more hop (ADR-0094).
fn back_to<'a>(at: &Paths, raw: &'a str) -> Option<&'a str> {
    return_path(raw).filter(|path| ![at.login, at.join, at.home].contains(path))
}

/// A value the address's query gives `name`, as written. Only values the pages check before use are read, and a
/// checked one needs no decoding.
fn query<'a>(uri: &'a Uri, name: &str) -> Option<&'a str> {
    uri.query()?.split('&').find_map(|pair| {
        pair.strip_prefix(name)
            .and_then(|rest| rest.strip_prefix('='))
    })
}

/// The color scheme a request's cookies keep, which the admin pages' footer shows (ADR-0070).
fn scheme_of(headers: &HeaderMap) -> Scheme {
    Scheme::from_cookies(cookies(headers))
}

/// A state-changing request, as Identity's checks read it.
fn change<'a>(headers: &'a HeaderMap, form: &'a str) -> Change<'a> {
    Change::new(
        cookies(headers),
        text(headers, &header::ORIGIN),
        fetch_site(headers),
        form,
    )
}

/// Every `Cookie` header, since HTTP/2 lets a browser split its cookies across several.
fn cookies(headers: &HeaderMap) -> Vec<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect()
}

/// A header's text, if it has one that is visible ASCII.
fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// Who acts from this browser, as the audit record names them.
fn browser(realm: Realm, headers: &HeaderMap, account: Option<crate::AccountId>) -> Actor {
    Actor::browser(
        realm,
        account,
        Device::from_user_agent(text(headers, &header::USER_AGENT)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A realm without codes needs none saved and has no set; a staff member needs a saved one.
    #[test]
    fn only_staff_without_a_saved_set_must_save_codes() {
        let set = |saved| CodeSet {
            made_at: SystemTime::UNIX_EPOCH,
            saved,
            unused: 3,
        };
        assert!(!Codes::Unneeded.unsaved());
        assert_eq!(Codes::Unneeded.set(), None);
        assert!(Codes::Held(None).unsaved());
        assert!(Codes::Held(Some(set(false))).unsaved());
        assert!(!Codes::Held(Some(set(true))).unsaved());
        assert_eq!(Codes::Held(Some(set(true))).set(), Some(set(true)));
    }

    /// Logging in to accept sets the session's cookie whatever the invite came to, and says why it was not accepted
    /// when it was not.
    #[tokio::test]
    async fn logging_in_to_accept_answers_each_outcome() {
        let token = SessionToken::generate(getrandom::fill).expect("a token");
        let mut seen = Vec::new();
        for accepted in [
            Acceptance::Accepted,
            Acceptance::Member,
            Acceptance::Expired,
            Acceptance::Other,
            Acceptance::LoggedOut,
            Acceptance::Disabled,
            Acceptance::Stale,
        ] {
            let response = accepted_at(&token, accepted);
            let status = response.status().as_u16();
            let cookie = response.headers().get(header::SET_COOKIE).is_some();
            let body = axum::body::to_bytes(response.into_body(), LARGEST_BODY)
                .await
                .expect("a body");
            let body: Value = serde_json::from_slice(&body).expect("JSON");
            seen.push((status, cookie, body));
        }
        let profile = (200, true, json!({"next": "/settings/profile"}));
        let refused = |why: &str| (400, true, json!({ "error": why }));
        let again = refused("this invite couldn't be accepted. Try again");
        assert_eq!(
            seen,
            [
                profile.clone(),
                profile,
                refused("this invite has ended. Log in, or ask the business's owner for a new one"),
                refused(
                    "this invite is for another account. Log in with the passkey of the account it was sent to"
                ),
                again.clone(),
                again.clone(),
                again,
            ]
        );
    }

    /// Each realm's pages name its people, say where to turn without a passkey, and show the Platform group to admins
    /// alone.
    #[test]
    fn each_realm_has_its_own_words() {
        assert_eq!(
            [Realm::Admin, Realm::Staff].map(|realm| (
                role(realm),
                invite_hint(realm),
                platform(realm)
            )),
            [
                ("Admin", "Ask an admin for an invite.", true),
                ("Staff", "Ask the business's owner for an invite.", false),
            ]
        );
    }

    /// A limit reads in whole hours when it is some, and in minutes otherwise, one of each without a plural.
    #[test]
    fn a_limit_is_spoken_in_hours_or_minutes() {
        let said = [
            Duration::from_hours(8),
            Duration::from_hours(1),
            Duration::from_mins(15),
            Duration::from_mins(1),
            Duration::from_mins(90),
        ]
        .map(spoken);
        assert_eq!(
            said,
            ["8 hours", "1 hour", "15 minutes", "1 minute", "90 minutes"]
        );
    }

    #[test]
    fn ago_names_the_largest_whole_unit() {
        let now = SystemTime::now();
        for (seconds, said) in [
            (0, "just now"),
            (59, "just now"),
            (60, "1 min ago"),
            (3599, "59 min ago"),
            (3600, "1 h ago"),
            (86_399, "23 h ago"),
            (86_400, "1 day ago"),
            (172_799, "1 day ago"),
            (172_800, "2 days ago"),
        ] {
            assert_eq!(
                ago(now - Duration::from_secs(seconds), now),
                said,
                "{seconds}"
            );
        }
        assert_eq!(ago(now + Duration::from_secs(90), now), "just now");
    }
}
