//! The admin pages and their JSON endpoints over HTTP, against a real database, with passkey-rs as the device.

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tetsu_kernel::{Captured, MailError, Mailbox, Reading, Requester};

use passkey::types::Passkey;
use serde_json::{Value, json};
use tetsu_postgres::test_support::TestDatabase;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::adapters::http::{PATHS, Web, router};
use crate::join_tests::{ORIGIN, as_db_admin, authenticate, party, register_keeping, with_link};
use crate::{Accounts, Origins};

const SCRIPT: &str = "/assets/passkey-test.js";
/// The admin's Profile, where logging in lands (ADR-0084), and so the page tests read a form token from.
pub(crate) const PROFILE: &str = "/settings/profile";
pub(crate) const SESSION_SCRIPT: &str = "/assets/session-test.js";
pub(crate) const MENU_SCRIPT: &str = "/assets/menu-test.js";
pub(crate) const CODES_SCRIPT: &str = "/assets/codes-test.js";
const POLICY: &str = "default-src 'none'; object-src 'none'; script-src 'self'; connect-src 'self'; \
                      style-src 'self'; font-src 'self'; img-src 'self'; base-uri 'none'; form-action 'self'; \
                      frame-ancestors 'none'";
const REFUSED: &str = "this request was refused";
pub(crate) const UNAVAILABLE: &str = "logging in is unavailable. Try again in a minute";

/// What was logged, from every test, since `report` is a plain function.
static REPORTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn report(line: &str) {
    REPORTED.lock().expect("reports").push(line.to_string());
}

pub(crate) fn reported(about: &str) -> bool {
    REPORTED
        .lock()
        .expect("reports")
        .iter()
        .any(|line| line.contains(about))
}

/// A response, read whole.
pub(crate) struct Reply {
    pub(crate) status: u16,
    head: String,
    pub(crate) body: String,
}

impl Reply {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (found, value) = line.split_once(": ")?;
            found.eq_ignore_ascii_case(name).then_some(value)
        })
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("JSON")
    }
}

/// A mailbox holding what a test set, or failing when it holds nothing at all.
struct Kept(Option<Vec<Captured>>);

impl Mailbox for Kept {
    fn captured(&self) -> Reading<'_> {
        Box::pin(std::future::ready(
            self.0.clone().ok_or(MailError::Unavailable),
        ))
    }
}

/// The mailbox most tests serve: one notice kept five minutes ago, whose text holds markup the page must escape.
pub(crate) fn sample_mailbox() -> Arc<dyn Mailbox> {
    Arc::new(Kept(Some(vec![Captured {
        recipient: "ada@example.com".into(),
        subject: "New login to your Tetsu account".into(),
        text: "You logged in from <b>Firefox</b> on Linux.".into(),
        html: "<script>alert(1)</script>".into(),
        at: std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 60 + 30),
    }])))
}

/// Serves Identity's routes on a port of their own, over a fresh database with Kurt Medley's link issued.
pub(crate) async fn serving() -> (SocketAddr, TestDatabase, String) {
    serving_with(sample_mailbox()).await
}

async fn serving_with(mailbox: Arc<dyn Mailbox>) -> (SocketAddr, TestDatabase, String) {
    let (admins, database, _, link) = with_link().await;
    (serve(admins, mailbox).await, database, link)
}

pub(crate) async fn serve<S: crate::ports::LoginStore + Send + Sync + 'static>(
    admins: Accounts<S>,
    mailbox: Arc<dyn Mailbox>,
) -> SocketAddr {
    listening(router(admins, web(mailbox))).await
}

/// Serves staff's routes, the invite's own among them, on a port of their own.
pub(crate) async fn serve_staff<S: crate::ports::StaffStore + Send + Sync + 'static>(
    staff: Accounts<S>,
) -> SocketAddr {
    serve_staff_posting(staff, Arc::new(Posted::default())).await
}

/// Serves staff's routes, sending the email they ask for to `post`.
pub(crate) async fn serve_staff_posting<S: crate::ports::StaffStore + Send + Sync + 'static>(
    staff: Accounts<S>,
    post: Arc<Posted>,
) -> SocketAddr {
    let web = Web {
        post,
        ..web(sample_mailbox())
    };
    listening(crate::staff_router(staff, web)).await
}

/// Every message a page sent, in order, or a refusal of each once told to fail.
#[derive(Default)]
pub(crate) struct Posted {
    pub(crate) sent: Mutex<Vec<tetsu_kernel::Message>>,
    pub(crate) failing: std::sync::atomic::AtomicBool,
    /// Whether Mail answers that it neither sent nor kept a message, as to an address off its allowlist.
    pub(crate) withholding: std::sync::atomic::AtomicBool,
}

impl tetsu_kernel::Mailer for Posted {
    fn send(
        &self,
        message: &tetsu_kernel::Message,
    ) -> impl Future<Output = Result<tetsu_kernel::Delivery, MailError>> + Send {
        let failing = self.failing.load(std::sync::atomic::Ordering::SeqCst);
        if !failing {
            self.sent.lock().expect("records").push(message.clone());
        }
        let withholding = self.withholding.load(std::sync::atomic::Ordering::SeqCst);
        let answer = match (failing, withholding) {
            (true, _) => Err(MailError::Unavailable),
            (false, true) => Ok(tetsu_kernel::Delivery::Withheld),
            (false, false) => Ok(tetsu_kernel::Delivery::Sent),
        };
        std::future::ready(answer)
    }
}

/// The pages' settings every test serves, with `mailbox` as the one Mail keeps.
fn web(mailbox: Arc<dyn Mailbox>) -> Web {
    Web {
        party: party(),
        origins: Origins::parse(&[ORIGIN]).expect("origins"),
        demo: true,
        stylesheet: "/assets/tetsu-test.css",
        script: SCRIPT,
        session_script: SESSION_SCRIPT,
        scheme_script: "/assets/scheme-test.js",
        menu_script: MENU_SCRIPT,
        codes_script: CODES_SCRIPT,
        mailbox,
        post: Arc::new(Posted::default()),
        businesses: Arc::new(Businesses),
        links: ORIGIN.to_string(),
        report,
    }
}

/// Businesses as tests find them: Fern Studio is business 4, at `fern-studio`, Oak Yard business 5, at `oak-yard`,
/// business 3 cannot be read, as when Tenancy's store is down, nor can the slug `down`, business 6, at `nul-studio`,
/// has a name no email can hold, and no other id or slug is a business's.
pub(crate) struct Businesses;

impl Businesses {
    fn answer(found: Option<i64>) -> Result<Option<crate::Business>, crate::Error> {
        match found {
            Some(3) => Err(crate::Error::Unavailable(
                "tenancy's store is down".to_string(),
            )),
            Some(4) => Ok(Some(crate::Business {
                id: crate::BusinessId::new(4),
                slug: "fern-studio".to_string(),
                name: "Fern Studio".to_string(),
            })),
            Some(5) => Ok(Some(crate::Business {
                id: crate::BusinessId::new(5),
                slug: "oak-yard".to_string(),
                name: "Oak Yard".to_string(),
            })),
            Some(6) => Ok(Some(crate::Business {
                id: crate::BusinessId::new(6),
                slug: "nul-studio".to_string(),
                name: "Nul\0Studio".to_string(),
            })),
            _ => Ok(None),
        }
    }
}

impl crate::BusinessNames for Businesses {
    fn named<'a>(&'a self, businesses: &'a [crate::BusinessId]) -> crate::Listing<'a> {
        let named = businesses
            .iter()
            .filter_map(|business| Self::answer(Some(business.get())).transpose())
            .collect();
        Box::pin(std::future::ready(named))
    }

    fn at<'a>(&'a self, slug: &'a str) -> crate::Finding<'a> {
        let id = match slug {
            "fern-studio" => Some(4),
            "oak-yard" => Some(5),
            "down" => Some(3),
            "nul-studio" => Some(6),
            _ => None,
        };
        Box::pin(std::future::ready(Self::answer(id)))
    }
}

/// Serves an app on a port of its own, noting each request's network.
async fn listening(app: axum::Router) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let address = listener.local_addr().expect("an address");
    let app = app.layer(axum::middleware::from_fn(requester));
    tokio::spawn(async move { axum::serve(listener, app).await });
    address
}

/// Notes each request's network as the site does behind one proxy: the last `X-Forwarded-For` entry, so a test
/// names its network, or this machine.
async fn requester(
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let local = std::net::IpAddr::from([127, 0, 0, 1]);
    let forwarded = request.headers().get_all("x-forwarded-for");
    let from = Requester::from_request(
        local,
        forwarded.iter().filter_map(|value| value.to_str().ok()),
        1,
    );
    request.extensions_mut().insert(from);
    next.run(request).await
}

pub(crate) async fn send(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Reply {
    send_bytes(address, method, path, headers, body.as_bytes()).await
}

/// Sends a request whose body may be any bytes, text or not.
pub(crate) async fn send_bytes(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Reply {
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: admin.example.com\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        let _ = write!(request, "{name}: {value}\r\n");
    }
    request.push_str("\r\n");
    let mut stream = TcpStream::connect(address).await.expect("connects");
    stream.write_all(request.as_bytes()).await.expect("sends");
    stream.write_all(body).await.expect("sends");
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.expect("reads");
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_default();
    let body = if head
        .to_ascii_lowercase()
        .contains("content-type: text/html")
    {
        as_read(body)
    } else {
        body.to_string()
    };
    Reply {
        status,
        head: head.to_string(),
        body,
    }
}

/// A page with each run of whitespace read as one space, and none before a tag's closing `>`, as a browser reads
/// markup, so tests do not depend on how a template is formatted (ADR-0083). It collapses whitespace inside `pre`
/// too, which no test checks.
fn as_read(page: &str) -> String {
    page.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" >", ">")
        .replace(" />", "/>")
}

/// What the passkey script sends: JSON, from the site itself, with the browser's cookie if it has one.
pub(crate) async fn post(address: SocketAddr, path: &str, cookie: &str, body: &Value) -> Reply {
    let headers = [
        ("Origin", ORIGIN),
        ("Sec-Fetch-Site", "same-origin"),
        ("Content-Type", "application/json"),
        ("Cookie", cookie),
        (
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0",
        ),
    ];
    send(address, "POST", path, &headers, &body.to_string()).await
}

pub(crate) async fn get(address: SocketAddr, path: &str, cookie: &str) -> Reply {
    send(address, "GET", path, &[("Cookie", cookie)], "").await
}

/// Joins with the link through the pages' endpoints, as the script would, and returns the passkey the device keeps
/// and the session cookie joining set.
pub(crate) async fn join(address: SocketAddr, link: &str) -> (Passkey, String) {
    let begun = post(address, "/join/begin", "", &json!({ "link": link }))
        .await
        .json();
    let (response, kept) = register_keeping(&begun["options"].to_string(), ORIGIN, true).await;
    let response: Value = serde_json::from_str(&response).expect("JSON");
    let finished = post(
        address,
        "/join/finish",
        "",
        &json!({"ceremony": begun["ceremony"], "response": response}),
    )
    .await;
    // Joining logs the admin in, with a session that rests on the link (ADR-0069).
    assert_eq!(
        (finished.status, finished.json()),
        (200, json!({"next": "/settings/profile"}))
    );
    assert!(
        finished
            .header("set-cookie")
            .is_some_and(|set| set.starts_with("__Host-tetsu-admin=")),
        "{}",
        finished.head
    );
    (kept, cookie_in(&finished))
}

/// The session cookie a response set, as the browser would send it back.
pub(crate) fn cookie_in(reply: &Reply) -> String {
    let set = reply.header("set-cookie").expect("a cookie");
    set.split(';').next().unwrap_or_default().to_string()
}

/// Logs in through the pages' endpoints, as the script would, sending `next` if given, and returns how finishing
/// answered.
pub(crate) async fn login_sending(
    address: SocketAddr,
    passkey: Passkey,
    presented: &str,
    next: Option<&str>,
) -> Reply {
    let begun = post(address, "/login/begin", "", &json!({})).await.json();
    let response = authenticate(&begun["options"].to_string(), ORIGIN, passkey, true).await;
    let response: Value = serde_json::from_str(&response).expect("JSON");
    let mut finish = json!({"ceremony": begun["ceremony"], "response": response});
    if let Some(next) = next {
        finish["next"] = json!(next);
    }
    post(address, "/login/finish", presented, &finish).await
}

/// The form token the admin's page carries.
pub(crate) fn form_on(page: &str) -> String {
    let (_, after) = page
        .split_once("name=\"form\" value=\"")
        .expect("a form token");
    after.split('"').next().unwrap_or_default().to_string()
}

/// Kurt Medley, joined and logged in through the pages: the server, the database, his cookie, and the form token
/// his page carries.
pub(crate) async fn logged_in() -> (SocketAddr, TestDatabase, String, String) {
    logged_in_with(sample_mailbox()).await
}

async fn logged_in_with(mailbox: Arc<dyn Mailbox>) -> (SocketAddr, TestDatabase, String, String) {
    let (address, database, link) = serving_with(mailbox).await;
    // A browser that joined presents that session when it logs in, which ends it.
    let (passkey, joined) = join(address, &link).await;
    let finished = login_sending(address, passkey, &joined, None).await;
    assert_eq!(
        (finished.status, finished.json()),
        (200, json!({"next": "/settings/profile"}))
    );
    let cookie = cookie_in(&finished);
    let page = get(address, PROFILE, &cookie).await;
    (address, database, cookie, form_on(&page.body))
}

/// Fails unless each of `parts` appears in `page`, in order, naming the first that does not and where it was sought.
pub(crate) fn assert_in_order(page: &Reply, parts: &[&str], path: &str) {
    let mut from = 0;
    for part in parts {
        let at = page.body[from..].find(part);
        assert!(
            at.is_some(),
            "{part} after byte {from} on {path}: {}",
            page.body
        );
        from += at.unwrap_or_default() + part.len();
    }
}

/// Logs a fresh admin out through the form on `path`, with that page's own form token, and checks the session
/// ended: the cookie is cleared, and the page now sends them to log in.
pub(crate) async fn logs_out_from(path: &str) {
    let (address, _database, cookie, _) = logged_in().await;
    let page = get(address, path, &cookie).await;
    let headers = [
        ("Origin", crate::join_tests::ORIGIN),
        ("Cookie", cookie.as_str()),
    ];
    let body = format!("form={}", form_on(&page.body));
    let logout = send(address, "POST", "/logout", &headers, &body).await;
    assert_eq!(logout.status, 303, "{path}");
    assert!(
        cookie_in(&logout).ends_with('='),
        "{path}: the cookie is cleared"
    );
    assert_eq!(
        get(address, path, &cookie).await.status,
        303,
        "{path}: the session ended"
    );
}

/// One text value the database answers.
pub(crate) async fn text(database: &TestDatabase, sql: &str) -> String {
    tetsu_postgres::connect(database)
        .await
        .expect("connects")
        .query_one(sql, &[])
        .await
        .expect("answers")
        .try_get(0)
        .expect("text")
}

/// Every path Identity serves is at the root of its realm's own host (ADR-0094), one segment or more, never a
/// path a browser could read as another host's.
#[test]
fn every_path_is_at_its_hosts_root() {
    assert!(PATHS.iter().all(|path| path.starts_with('/')
        && !path.starts_with("//")
        && !path.ends_with('/')
        || *path == "/"));
}

/// Adds a passkey through the pages' endpoints, as the script would, and returns how finishing answered.
async fn add_passkey(address: SocketAddr, cookie: &str, form: &str) -> Reply {
    let request = json!({ "form": form });
    let begun = post(address, "/passkeys/begin", cookie, &request)
        .await
        .json();
    let (response, _) = register_keeping(&begun["options"].to_string(), ORIGIN, true).await;
    let response: Value = serde_json::from_str(&response).expect("JSON");
    let finish = json!({"form": form, "ceremony": begun["ceremony"], "response": response});
    post(address, "/passkeys/finish", cookie, &finish).await
}

/// Posts the admin page's logout form from `origin`.
pub(crate) async fn logout(address: SocketAddr, origin: &str, cookie: &str, form: &str) -> Reply {
    let headers = [("Origin", origin), ("Cookie", cookie)];
    send(
        address,
        "POST",
        "/logout",
        &headers,
        &format!("form={form}"),
    )
    .await
}

/// An admin joins and logs in as the passkey script would, sees their page, and adds a second passkey; with
/// two, the page offers no third.
#[tokio::test]
async fn an_admin_joins_logs_in_and_adds_a_passkey() {
    let (address, database, cookie, form) = logged_in().await;
    let page = get(address, "/settings/security", &cookie).await;
    assert_eq!(
        (page.status, page.header("content-security-policy")),
        (200, Some(POLICY))
    );
    let account = "SELECT encode(uuid_send(user_handle), 'base64') FROM identity.admins";
    let handle = text(&database, account).await;
    let user = handle
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_");
    for shown in [
        "<tetsu-passkeys user=",
        "Kurt Medley",
        "Synced passkey",
        "action=\"add\"",
        &format!("user=\"{user}\""),
    ] {
        assert!(page.body.contains(shown), "{shown} in {}", page.body);
    }
    let added = add_passkey(address, &cookie, &form).await;
    assert_eq!(
        (added.status, added.json()),
        (200, json!({"next": "/settings/security"}))
    );
    let page = get(address, "/settings/security", &cookie).await;
    assert_eq!(
        page.body.matches("Synced passkey").count(),
        2,
        "{}",
        page.body
    );
    assert!(!page.body.contains("action=\"add\""), "two is the most");
}

/// Ten minutes after logging in, the page no longer offers to add a passkey, which the server would refuse, and
/// says how to get it back.
#[tokio::test]
async fn a_stale_login_is_told_to_login_again_to_add_a_passkey() {
    let (address, database, cookie, _) = logged_in().await;
    as_db_admin(
        &database,
        "UPDATE identity.admin_sessions SET proven_at = now() - interval '11 minutes'",
    )
    .await;
    let page = get(address, "/settings/security", &cookie).await;
    assert!(!page.body.contains("action=\"add\""), "{}", page.body);
    assert!(
        page.body.contains("Log in again to add a passkey."),
        "{}",
        page.body
    );
}

/// A login counts as fresh for under ten minutes, and one that starts after now counts too.
#[test]
fn a_login_is_fresh_for_under_ten_minutes_and_a_session_never_proven_never_is() {
    use std::time::{Duration, SystemTime};
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    let started = |seconds: i64| {
        let offset = Duration::from_secs(seconds.unsigned_abs());
        if seconds < 0 {
            now - offset
        } else {
            now + offset
        }
    };
    assert_eq!(
        [0, -599, -600, -601, 60]
            .map(|seconds| crate::adapters::http::fresh(Some(started(seconds)), now)),
        [true, true, false, false, true]
    );
    assert!(!crate::adapters::http::fresh(None, now));
}

/// Logging out clears the cookie and sends the browser to log in, and the admin's page then does the same.
#[tokio::test]
async fn logging_out_clears_the_cookie() {
    let (address, _database, cookie, form) = logged_in().await;
    let out = logout(address, ORIGIN, &cookie, &form).await;
    let cleared = "__Host-tetsu-admin=; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=0";
    assert_eq!(
        (out.status, out.header("location"), out.header("set-cookie")),
        (303, Some("/login"), Some(cleared))
    );
    let page = get(address, "/", &cookie).await;
    assert_eq!(page.header("location"), Some("/login"));
}

/// Logging out records its ending once, naming the admin at the device they logged out from, and the session; a
/// second logout with the same cookie ends nothing, and records nothing more (#167, `v5.0.0-16.3.1`).
#[tokio::test]
async fn logging_out_is_recorded() {
    let (address, database, cookie, form) = logged_in().await;
    let ended = text(
        &database,
        "SELECT admin_id || ' ' || id FROM identity.admin_sessions",
    )
    .await;
    let headers = [
        ("Origin", ORIGIN),
        ("Cookie", cookie.as_str()),
        (
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0",
        ),
    ];
    let body = format!("form={form}");
    for _ in 0..2 {
        let out = send(address, "POST", "/logout", &headers, &body).await;
        assert_eq!(out.status, 303);
    }
    let recorded = text(
        &database,
        "SELECT coalesce(string_agg(concat_ws(' ', payload->>'actor', payload->>'outcome',
             payload->>'admin_id', payload->>'session'), '|'), '')
         FROM identity.outbox_global WHERE event_type = 'identity.logged_out'",
    )
    .await;
    let (admin, session) = ended.split_once(' ').expect("an admin and a session");
    assert_eq!(
        recorded,
        format!("admin-{admin}@Firefox on Linux changed {admin} {session}")
    );
}

/// The pages before login load Tetsu's own script under the admin pages' policy, and are kept by no cache. A
/// browser with no live session asking for the admin's page is sent to log in.
#[tokio::test]
async fn the_pages_run_only_tetsus_own_script() {
    let (address, _database, _) = serving().await;
    for path in ["/login", "/join"] {
        let page = get(address, path, "").await;
        assert_eq!(
            (
                page.status,
                page.header("content-security-policy"),
                page.header("cache-control")
            ),
            (200, Some(POLICY), Some("no-store")),
            "{path}"
        );
        // A posted form, such as logging out, then carries the page's real origin, not null.
        assert_eq!(
            page.header("referrer-policy"),
            Some("same-origin"),
            "{path}"
        );
        assert!(
            page.body
                .contains(&format!("<script type=\"module\" src=\"{SCRIPT}\">")),
            "{path}"
        );
    }
    let unknown = format!("__Host-tetsu-admin={}", "ab".repeat(32));
    for cookie in ["", unknown.as_str()] {
        let page = get(address, "/", cookie).await;
        assert_eq!(
            (page.status, page.header("location")),
            (303, Some("/login")),
            "{cookie}"
        );
    }
}

/// Each page before login offers its one action as a passkey island, in the shared button's look, under Tetsu's
/// wordmark, which links home, with no note above it and no "Runs on Tetsu" footer.
#[tokio::test]
async fn each_page_offers_one_passkey_island() {
    let (address, _database, _) = serving().await;
    for (path, action) in [("/login", "login"), ("/join", "join")] {
        let page = get(address, path, "").await;
        for absent in ["role=\"note\"", "Runs on"] {
            assert!(!page.body.contains(absent), "{absent} in {}", page.body);
        }
        for shown in [
            format!("<tetsu-passkey base=\"\" action=\"{action}\""),
            "viewBox=\"0 0 564 144\"".to_string(),
            "<a href=\"/\" aria-label=\"Tetsu home\"".to_string(),
            "disabled:opacity-50 rounded-full font-medium focus-visible:outline-2".to_string(),
        ] {
            assert!(page.body.contains(&shown), "{shown} in {}", page.body);
        }
    }
}

/// A passkey on one device is listed as one, not as synced.
/// The admins' router serves none of the requests only staff have, reading and accepting an invite: they are
/// answered as any address the admins' host does not serve, never as staff's (#111, ADR-0094).
#[tokio::test]
async fn the_admins_router_serves_no_staff_request() {
    let (address, _database, cookie, _) = logged_in().await;
    for path in [
        "/join/invitation",
        "/join/accept/begin",
        "/join/accept/finish",
    ] {
        let sent = post(address, path, &cookie, &json!({ "link": "L" })).await;
        assert_eq!(sent.status, 405, "{path}: {}", sent.body);
        let read = get(address, path, &cookie).await;
        assert_eq!(read.status, 404, "{path}: {}", read.body);
    }
}

/// A path on the admins' host that Identity does not serve sends anyone logged out to log in, so no one can map the
/// admin pages without a session, and shows a logged-in admin the site's not-found page.
#[tokio::test]
async fn an_unknown_admin_path_is_a_login_or_not_found() {
    let (address, _database, cookie, _) = logged_in().await;
    let unknown = format!("__Host-tetsu-admin={}", "ab".repeat(32));
    for path in ["/nowhere", "/a/b"] {
        for logged_out in ["", unknown.as_str()] {
            let page = get(address, path, logged_out).await;
            let back = format!("/login?next={path}");
            assert_eq!(
                (page.status, page.header("location")),
                (303, Some(back.as_str())),
                "{path} {logged_out}"
            );
        }
        let page = get(address, path, &cookie).await;
        assert_eq!(
            (page.status, page.header("cache-control")),
            (404, Some("no-store")),
            "{path}"
        );
        // The site's own not-found page, as any wrong address gets.
        for shown in [
            "<title>Page not found – Tetsu</title>",
            "aria-label=\"404\"",
            "There is nothing booked at this address.",
        ] {
            assert!(page.body.contains(shown), "{shown} in {}", page.body);
        }
    }
}

#[tokio::test]
async fn a_passkey_on_one_device_is_listed_as_one() {
    let (address, database, cookie, _) = logged_in().await;
    as_db_admin(
        &database,
        "UPDATE identity.passkeys SET passkey = jsonb_set(passkey, '{cred,backup_state}', 'false')",
    )
    .await;
    let page = get(address, "/settings/security", &cookie).await;
    assert!(page.body.contains("Passkey on one device"), "{}", page.body);
}

/// Each of `paths` refuses a request from another site, or from no site it can read, as not from the site.
pub(crate) async fn refuses_other_sites(address: SocketAddr, paths: &[&str]) {
    let json = ("Content-Type", "application/json");
    for path in paths {
        for headers in [
            vec![
                ("Origin", "https://evil.example"),
                ("Sec-Fetch-Site", "cross-site"),
                json,
            ],
            vec![("Origin", ORIGIN), ("Sec-Fetch-Site", "cross-site"), json],
            vec![("Sec-Fetch-Site", "same-origin"), json],
            // Sent but not readable as text is never taken for not sent.
            vec![
                ("Origin", ORIGIN),
                ("Sec-Fetch-Site", "s\u{e9}me-origin"),
                json,
            ],
        ] {
            let refused = send(address, "POST", path, &headers, "{}").await;
            assert_eq!(
                (refused.status, refused.json()),
                (403, json!({ "error": REFUSED })),
                "{path}"
            );
        }
    }
}

/// A request before login is read only if it comes from the site, as both its origin and, when sent, its
/// `Sec-Fetch-Site` say, and only as a JSON object; each endpoint refuses alike.
#[tokio::test]
async fn requests_before_login_come_from_the_site_as_json() {
    let (address, _database, _) = serving().await;
    let paths = [
        "/login/begin",
        "/login/finish",
        "/join/begin",
        "/join/finish",
    ];
    refuses_other_sites(address, &paths).await;
    let begin = |kind: &'static str, body: &'static str| {
        let headers = [("Origin", ORIGIN), ("Content-Type", kind)];
        async move { send(address, "POST", "/login/begin", &headers, body).await }
    };
    assert_eq!(begin("text/plain", "{}").await.status, 415);
    for body in ["[]", "not JSON"] {
        assert_eq!(begin("application/json", body).await.status, 400, "{body}");
    }
    let started = begin("application/json; charset=utf-8", "{}").await;
    assert_eq!(
        (
            started.status,
            started.header("cache-control"),
            started.json()["options"]["publicKey"]["timeout"].as_u64()
        ),
        (200, Some("no-store"), Some(60_000))
    );
}

/// A ceremony the use case refuses gets its one refusal, the same whatever was wrong.
#[tokio::test]
async fn refused_ceremonies_get_their_one_refusal() {
    let (address, _database, _) = serving().await;
    let said = [
        (
            "/login/finish",
            json!({"ceremony": 1}),
            "this login didn't work. Try again",
        ),
        (
            "/join/begin",
            json!({"link": "not a link"}),
            "this invite has ended. Log in, or ask an admin for a new one",
        ),
        (
            "/join/finish",
            json!({}),
            "this invite has ended. Log in, or ask an admin for a new one",
        ),
    ];
    for (path, body, refusal) in said {
        let refused = post(address, path, "", &body).await;
        assert_eq!(
            (refused.status, refused.json()),
            (400, json!({ "error": refusal })),
            "{path}"
        );
    }
}

/// A logged-in change needs the session's form token from the site, and a live session: without the token it is
/// forbidden, once logged out it is unauthorized, and it is read only as JSON. Logging out from elsewhere is
/// forbidden and ends nothing.
#[tokio::test]
async fn logged_in_changes_need_the_session_and_its_form_token() {
    let (address, _database, cookie, form) = logged_in().await;
    for path in ["/passkeys/begin", "/passkeys/finish"] {
        let refused = post(address, path, &cookie, &json!({})).await;
        assert_eq!(
            (refused.status, refused.json()),
            (403, json!({ "error": REFUSED })),
            "{path}"
        );
        let headers = [
            ("Origin", ORIGIN),
            ("Cookie", cookie.as_str()),
            ("Content-Type", "text/plain"),
        ];
        assert_eq!(
            send(address, "POST", path, &headers, "{}").await.status,
            415,
            "{path}"
        );
    }
    let refused = logout(address, "https://evil.example", &cookie, &form).await;
    assert_eq!(refused.status, 403);
    // A form shows pages, so the refusal is one that says nothing changed.
    assert_eq!(
        refused.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert!(refused.body.contains("Nothing changed"), "{}", refused.body);
    assert_eq!(
        get(address, PROFILE, &cookie).await.status,
        200,
        "still logged in"
    );
    logout(address, ORIGIN, &cookie, &form).await;
    let ended = post(
        address,
        "/passkeys/begin",
        &cookie,
        &json!({ "form": form }),
    )
    .await;
    assert_eq!(
        (ended.status, ended.json()),
        (401, json!({"error": "you are logged out; log in again"}))
    );
}

/// A refused form gets the site's error page, as a wrong address does, in the visitor's color scheme.
#[tokio::test]
async fn a_refused_form_gets_the_sites_error_page() {
    let (address, _database, cookie, form) = logged_in().await;
    let dark = format!("{cookie}; theme=dark");
    let refused = logout(address, "https://evil.example", &dark, &form).await;
    assert_eq!(refused.status, 403);
    shows(
        &refused.body,
        &[
            "<title>Nothing changed – Tetsu</title>",
            "aria-label=\"403\"",
            "data-scheme=\"dark\"",
            "Back to Tetsu",
        ],
    );
}

/// A failure of the server is unavailable to the browser, which learns nothing more, and logged.
#[tokio::test]
async fn failures_of_the_server_are_unavailable() {
    let revoke = |function: &str| {
        format!("REVOKE EXECUTE ON FUNCTION identity.{function} FROM tetsu_identity")
    };
    let (address, database, cookie, form) = logged_in().await;
    as_db_admin(&database, &revoke("account(bytea)")).await;
    let page = get(address, PROFILE, &cookie).await;
    assert_eq!(
        (page.status, page.header("cache-control")),
        (503, Some("no-store"))
    );
    as_db_admin(&database, &revoke("log_out(bytea, text)")).await;
    let out = logout(address, ORIGIN, &format!("{cookie}; theme=light"), &form).await;
    assert_eq!(out.status, 503);
    shows(
        &out.body,
        &["Unavailable", "aria-label=\"503\"", "data-scheme=\"light\""],
    );
    as_db_admin(&database, &revoke("use_session(bytea, text)")).await;
    assert_eq!(get(address, "/", &cookie).await.status, 503);
    assert_eq!(get(address, "/nowhere", &cookie).await.status, 503);
    let refused = post(
        address,
        "/passkeys/begin",
        &cookie,
        &json!({ "form": form }),
    )
    .await;
    assert_eq!(
        (refused.status, refused.json()),
        (503, json!({ "error": UNAVAILABLE }))
    );
    as_db_admin(&database, &revoke("begin_login(bytea, jsonb)")).await;
    let refused = post(address, "/login/begin", "", &json!({})).await;
    assert_eq!(
        (refused.status, refused.json()),
        (503, json!({ "error": UNAVAILABLE }))
    );
    assert!(reported(
        "identity: could not show an admin's page: storage failed"
    ));
    assert!(reported(
        "identity: a passkey request failed: storage failed"
    ));
    assert!(reported(
        "identity: could not log an admin out: storage failed"
    ));
}

/// The JSON's shape alone: each object's keys, each array's first item, and each value's kind, so two sets of
/// options compare equal when only their challenges and IDs differ.
fn shape(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (key.clone(), shape(value)))
            .collect(),
        Value::Array(items) => Value::Array(items.iter().take(1).map(shape).collect()),
        Value::String(_) => json!("text"),
        Value::Number(_) => json!("number"),
        Value::Bool(_) => json!("bool"),
        Value::Null => Value::Null,
    }
}

/// The passkey script is tested against a fixture of the options these endpoints send, so the fixture must keep
/// their shape: registering with a passkey held, and logging in.
#[tokio::test]
async fn the_scripts_fixture_has_the_options_shapes() {
    let (address, _database, cookie, form) = logged_in().await;
    let add = post(
        address,
        "/passkeys/begin",
        &cookie,
        &json!({ "form": form }),
    )
    .await;
    let sign = post(address, "/login/begin", "", &json!({})).await;
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../web/src/passkey/fixtures/options.json"
    ))
    .expect("JSON");
    assert_eq!(
        shape(&json!({"creation": add.json()["options"], "request": sign.json()["options"]})),
        shape(&fixture)
    );
}

/// Posts to a step before login from the network `from` names, as the site's proxy would add it.
async fn post_from(address: SocketAddr, path: &str, from: &str, body: &Value) -> Reply {
    let headers = [
        ("Origin", ORIGIN),
        ("Content-Type", "application/json"),
        ("X-Forwarded-For", from),
    ];
    send(address, "POST", path, &headers, &body.to_string()).await
}

/// Each step before login is held to its limit: thirty login begins, ten join steps, and ten failed logins from
/// one network, each then refused with when to try again; failed joins are not failed logins, and another network
/// is not held back (ADR-0072).
#[tokio::test]
async fn each_step_before_login_is_held_to_its_network_s_limit() {
    let (address, _database, _) = serving().await;
    let bad = json!({"ceremony": "x", "response": {}, "link": "x"});
    let statuses = async |path: &str, from: &str, times: usize| {
        let mut seen = Vec::new();
        for _ in 0..times {
            seen.push(post_from(address, path, from, &bad).await.status);
        }
        seen
    };
    assert_eq!(
        statuses("/login/begin", "192.0.2.1", 31).await[29..],
        [200, 429]
    );
    assert_eq!(statuses("/join/begin", "192.0.2.2", 5).await, [400; 5]);
    assert_eq!(
        statuses("/join/finish", "192.0.2.2", 6).await,
        [400, 400, 400, 400, 400, 429]
    );
    assert_eq!(statuses("/login/finish", "192.0.2.2", 10).await, [400; 10]);
    let refused = post_from(address, "/login/finish", "192.0.2.2", &bad).await;
    assert_eq!(refused.status, 429, "{}", refused.body);
    assert_eq!(refused.header("retry-after"), Some("60"));
    assert_eq!(
        refused.body,
        json!({"error": "too many tries from your network. Try again in a minute"}).to_string()
    );
    assert_eq!(statuses("/login/finish", "192.0.2.3", 1).await, [400]);
}

/// A refusal by a limit says when in whole minutes, and asks for at least a second's wait.
#[tokio::test]
async fn a_limit_says_when_to_try_again() {
    for (wait, retry, when) in [
        (0, "1", "a minute"),
        (60, "60", "a minute"),
        (61, "61", "2 minutes"),
        (3600, "3600", "60 minutes"),
    ] {
        let response = crate::adapters::http::limited(std::time::Duration::from_secs(wait));
        assert_eq!(response.status(), 429);
        assert_eq!(response.headers()["retry-after"], retry, "{wait}");
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("a body");
        let said = format!("too many tries from your network. Try again in {when}");
        assert_eq!(body, json!({ "error": said }).to_string(), "{wait}");
    }
}

/// The mailbox shows each kept message's text, escaped, to a logged-in admin, linked from their sidebar; its HTML
/// never reaches the page.
#[tokio::test]
async fn an_admin_reads_the_mailbox() {
    let (address, _database, cookie, _) = logged_in().await;
    assert!(
        get(address, PROFILE, &cookie)
            .await
            .body
            .contains(r#"href="/mailbox""#)
    );
    let page = get(address, "/mailbox", &cookie).await;
    assert_eq!(
        (page.status, page.header("cache-control")),
        (200, Some("no-store"))
    );
    for shown in [
        "<h2 class=\"text-mini font-medium text-ink\">New login to your Tetsu account</h2>",
        "To ada@example.com · 5 min ago",
        "You logged in from &#60;b&#62;Firefox&#60;/b&#62; on Linux.",
        r#"href="/mailbox" aria-current="page""#,
    ] {
        assert!(page.body.contains(shown), "{shown} in {}", page.body);
    }
    assert!(!page.body.contains("alert(1)"));
}

/// An empty mailbox says so, and one that cannot be read is unavailable and reported.
#[tokio::test]
async fn an_empty_or_unreadable_mailbox_says_so() {
    let (address, _database, cookie, _) = logged_in_with(Arc::new(Kept(Some(Vec::new())))).await;
    let empty = get(address, "/mailbox", &cookie).await;
    assert!(empty.body.contains("Nothing kept yet."), "{}", empty.body);
    let (address, _database, cookie, _) = logged_in_with(Arc::new(Kept(None))).await;
    let broken = get(address, "/mailbox", &cookie).await;
    assert_eq!(broken.status, 503);
    assert!(reported(
        "identity: could not show the mailbox: temporarily unavailable: mail's store failed; its log says why"
    ));
}

/// Anyone logged out is sent to log in and back; a session that cannot be checked is unavailable.
#[tokio::test]
async fn the_mailbox_is_for_admins_alone() {
    let (address, database, cookie, _) = logged_in().await;
    let outside = get(address, "/mailbox", "").await;
    assert_eq!(
        (outside.status, outside.header("location")),
        (303, Some("/login?next=/mailbox"))
    );
    as_db_admin(
        &database,
        "REVOKE EXECUTE ON FUNCTION identity.use_session(bytea, text) FROM tetsu_identity",
    )
    .await;
    assert_eq!(get(address, "/mailbox", &cookie).await.status, 503);
    assert!(reported(
        "identity: could not show the mailbox: storage failed"
    ));
}

/// A disabled admin's live session no longer opens the mailbox.
#[tokio::test]
async fn a_disabled_admin_cannot_read_the_mailbox() {
    let (address, database, cookie, _) = logged_in().await;
    assert_eq!(get(address, "/mailbox", &cookie).await.status, 200);
    as_db_admin(&database, "UPDATE identity.admins SET disabled_at = now()").await;
    let refused = get(address, "/mailbox", &cookie).await;
    assert_eq!(
        (refused.status, refused.header("location")),
        (303, Some("/login?next=/mailbox"))
    );
}

/// A mailer that keeps what it is handed.
pub(crate) struct Handed(pub(crate) Mutex<Vec<tetsu_kernel::Message>>);

impl tetsu_kernel::Mailer for Handed {
    fn send(
        &self,
        message: &tetsu_kernel::Message,
    ) -> impl std::future::Future<Output = Result<tetsu_kernel::Delivery, MailError>> + Send {
        self.0.lock().expect("a lock").push(message.clone());
        std::future::ready(Ok(tetsu_kernel::Delivery::Sent))
    }
}

/// A dispatcher of Identity's notices over `database`, and the mailer that keeps what they hand it.
pub(crate) async fn told(database: &TestDatabase) -> (tetsu_postgres::Dispatcher, Arc<Handed>) {
    let mailer = Arc::new(Handed(Mutex::new(Vec::new())));
    let pool = tetsu_postgres::pool(&database.as_app()).expect("a pool");
    let dispatcher =
        tetsu_postgres::Dispatcher::new(pool, &["identity"], vec![crate::notices(mailer.clone())])
            .await
            .expect("a dispatcher");
    (dispatcher, mailer)
}

/// The events a real join and login record reach the notices as they expect them: the admin is told of the
/// passkey joining stored and of the login, at their address.
#[tokio::test]
async fn a_real_join_and_login_are_told_to_the_admin() {
    let (_, database, _, _) = logged_in().await;
    as_db_admin(
        &database,
        "UPDATE identity.admins SET email = 'kurt@example.com'",
    )
    .await;
    let (dispatcher, mailer) = told(&database).await;
    dispatcher.deliver_due().await.expect("delivers");
    let sent = mailer.0.lock().expect("a lock").clone();
    let mut subjects: Vec<&str> = sent.iter().map(tetsu_kernel::Message::subject).collect();
    subjects.sort_unstable();
    assert_eq!(
        subjects,
        [
            "A passkey was added to your Tetsu account",
            "New login to your Tetsu account"
        ]
    );
    assert!(
        sent.iter()
            .all(|message| message.to().as_str() == "kurt@example.com")
    );
}

/// Asserts a page shows each of `shown`.
fn shows(body: &str, shown: &[&str]) {
    for shown in shown {
        assert!(body.contains(shown), "{shown} in {body}");
    }
}
