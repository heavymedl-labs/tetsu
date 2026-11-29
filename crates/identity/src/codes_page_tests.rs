//! A staff member's recovery codes page over HTTP (ADR-0097), against a real database: who is sent to it, making a
//! set and seeing it once, saving it, and how Security lists it after.

use std::net::SocketAddr;
use std::sync::Arc;

use tetsu_postgres::test_support::TestDatabase;

use crate::codes_tests::{started, without_codes};
use crate::http_tests::{CODES_SCRIPT, Posted, Reply, form_on, get, send, serve_staff_posting};
use crate::join_tests::{ORIGIN, as_db_admin, number, replace};
use crate::team_page_tests::submit;
use crate::team_tests::{FEN, MAE, OLU, team};

const CODES: &str = "/settings/recovery-codes";
const SAVE: &str = "/settings/recovery-codes/save";
const SECURITY: &str = "/settings/security";

/// The staff pages served over the team's database.
async fn serving() -> (SocketAddr, TestDatabase) {
    let (staff, database) = team().await;
    let address = serve_staff_posting(staff, Arc::new(Posted::default())).await;
    (address, database)
}

/// Where an answer sends the browser.
fn location(reply: &Reply) -> (u16, Option<&str>) {
    (reply.status, reply.header("location"))
}

/// The codes a page shows, in its list.
fn codes_on(page: &str) -> Vec<String> {
    let Some((_, list)) = page.split_once("data-codes") else {
        return Vec::new();
    };
    let list = list.split("</ol>").next().unwrap_or_default();
    list.split("<li>")
        .skip(1)
        .filter_map(|item| item.split("</li>").next())
        .map(str::to_string)
        .collect()
}

/// The set id a page's save form names.
fn set_on(page: &str) -> String {
    let (_, after) = page.split_once("name=\"set\" value=\"").expect("a set id");
    after.split('"').next().unwrap_or_default().to_string()
}

/// A staff member with no saved codes is sent to save them from every page of theirs, a business's too, while one
/// with a saved set is not; logging out still works.
#[tokio::test]
async fn staff_without_saved_codes_are_sent_to_save_them() {
    let (address, database) = serving().await;
    without_codes(&database, OLU).await;
    let olu = started(&database, OLU, true, 0).await;
    for path in [
        "/settings/profile",
        SECURITY,
        "/settings/preferences",
        "/fern-studio/settings/team",
    ] {
        assert_eq!(
            location(&get(address, path, &olu).await),
            (303, Some(CODES)),
            "{path}"
        );
    }
    let mae = started(&database, MAE, true, 0).await;
    assert_eq!(get(address, "/settings/profile", &mae).await.status, 200);
    let page = get(address, CODES, &olu).await;
    let headers = [("Origin", ORIGIN), ("Cookie", olu.as_str())];
    let body = format!("form={}", form_on(&page.body));
    let out = send(
        address,
        "POST",
        &format!("/logout?next={CODES}"),
        &headers,
        &body,
    )
    .await;
    assert_eq!(
        location(&out),
        (303, Some("/login?next=/settings/recovery-codes"))
    );
}

/// A staff member without codes, logged in a moment ago, with the set the page made for them: their cookie, the
/// page's form token, and its answer.
async fn made_for_olu(address: SocketAddr, database: &TestDatabase) -> (String, String, Reply) {
    without_codes(database, OLU).await;
    let cookie = started(database, OLU, true, 0).await;
    let form = form_on(&get(address, CODES, &cookie).await.body);
    let made = submit(address, CODES, &cookie, &[("form", &form)]).await;
    assert_eq!(made.status, 200, "{}", made.body);
    (cookie, form, made)
}

/// The page offers to make codes, never storing or sending its address, and making shows ten codes once.
#[tokio::test]
async fn codes_are_made_and_shown_once() {
    let (address, database) = serving().await;
    without_codes(&database, OLU).await;
    let cookie = started(&database, OLU, true, 0).await;
    let before = get(address, CODES, &cookie).await;
    assert_eq!(before.status, 200);
    assert_eq!(before.header("referrer-policy"), Some("same-origin"));
    assert_eq!(before.header("cache-control"), Some("no-store"));
    assert!(
        before
            .body
            .contains(&format!("<script type=\"module\" src=\"{CODES_SCRIPT}\">"))
    );
    assert!(before.body.contains(&format!("action=\"{CODES}\"")));
    assert!(before.body.contains("Make my codes"));
    assert_eq!(codes_on(&before.body), Vec::<String>::new());
    let (cookie, _, made) = made_for_olu(address, &database).await;
    assert_eq!(made.header("referrer-policy"), Some("same-origin"));
    let codes = codes_on(&made.body);
    assert_eq!(codes.len(), 10);
    for code in &codes {
        let groups: Vec<usize> = code.split('-').map(str::len).collect();
        assert_eq!(groups, [5, 5, 5, 4, 4], "{code}");
        assert!(
            code.bytes()
                .all(|byte| byte == b'-' || b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&byte))
        );
    }
    assert!(made.body.contains("saved these codes"));
    let stored = "SELECT count(*) FROM identity.staff_recovery_codes WHERE staff_id = 1";
    assert_eq!(number(&database, stored).await, 10);
    assert_eq!(
        codes_on(&get(address, CODES, &cookie).await.body),
        Vec::<String>::new()
    );
}

/// Saving needs the box ticked and the set shown, once, and goes to Security, which lists the codes.
#[tokio::test]
async fn saving_codes_goes_to_security() {
    let (address, database) = serving().await;
    let (cookie, form, made) = made_for_olu(address, &database).await;
    let set = set_on(&made.body);
    let unticked = submit(address, SAVE, &cookie, &[("form", &form), ("set", &set)]).await;
    assert_eq!(location(&unticked), (303, Some(CODES)));
    let saved = [
        ("form", form.as_str()),
        ("set", set.as_str()),
        ("saved", "yes"),
    ];
    assert_eq!(
        location(&submit(address, SAVE, &cookie, &saved).await),
        (303, Some(SECURITY))
    );
    let again = submit(address, SAVE, &cookie, &saved).await;
    assert_eq!(location(&again), (303, Some(CODES)), "a set saves once");
    assert_eq!(
        location(&get(address, CODES, &cookie).await),
        (303, Some(SECURITY))
    );
    let security = get(address, SECURITY, &cookie).await;
    assert_eq!(security.status, 200);
    assert!(security.body.contains("Recovery codes"));
    assert!(security.body.contains("10 of 10 left"));
    assert!(security.body.contains("Made just now"));
    assert!(security.body.contains("Make new codes"));
}

/// A session that may not make codes is asked to log in again, and a form to make them anyway makes none; Security
/// says why it offers none.
#[tokio::test]
async fn an_old_session_logs_in_again_to_make_codes() {
    let (address, database) = serving().await;
    without_codes(&database, OLU).await;
    let olu = started(&database, OLU, false, 11).await;
    let page = get(address, CODES, &olu).await;
    assert_eq!(page.status, 200);
    assert!(!page.body.contains("Make my codes"));
    assert!(
        page.body
            .contains(&format!("action=\"/logout?next={CODES}\""))
    );
    assert!(page.body.contains("Log in again"));
    let form = form_on(&page.body);
    assert_eq!(
        location(&submit(address, CODES, &olu, &[("form", &form)]).await),
        (303, Some(CODES))
    );
    let stored = "SELECT count(*) FROM identity.staff_recovery_codes";
    assert_eq!(number(&database, stored).await, 0);
    let joined = started(&database, OLU, false, 2).await;
    assert!(
        get(address, CODES, &joined)
            .await
            .body
            .contains("Make my codes")
    );
    // The team's sets were saved with no codes left, as if every one were used.
    let mae = started(&database, MAE, true, 11).await;
    let security = get(address, SECURITY, &mae).await;
    assert!(security.body.contains("0 of 10 left"));
    assert!(security.body.contains("Log in again to make new codes."));
    assert!(!security.body.contains("Make new codes</button>"));
}

/// The route each refused request was recorded under, oldest first.
pub(crate) async fn refused_routes(database: &TestDatabase) -> String {
    crate::http_tests::text(
        database,
        "SELECT string_agg(payload->>'route', ' ' ORDER BY occurred_at, id) FROM identity.outbox_global
         WHERE event_type = 'identity.request_refused'",
    )
    .await
}

/// Someone logged out is sent to log in, returning to the codes page; a form from elsewhere, or naming no set, is
/// refused and recorded under its own route; and one naming a set not theirs saves nothing.
#[tokio::test]
async fn the_codes_forms_are_checked() {
    let (address, database) = serving().await;
    without_codes(&database, FEN).await;
    let next = "/login?next=/settings/recovery-codes";
    assert_eq!(location(&get(address, CODES, "").await), (303, Some(next)));
    // A form token is checked before the session, so a form with neither is refused, not sent to log in.
    assert_eq!(
        submit(address, CODES, "", &[("form", "x")]).await.status,
        403
    );
    let fen = started(&database, FEN, true, 0).await;
    let form = form_on(&get(address, CODES, &fen).await.body);
    let elsewhere = [
        ("Origin", "https://evil.example"),
        ("Cookie", fen.as_str()),
        ("Content-Type", "application/x-www-form-urlencoded"),
    ];
    let forged = send(address, "POST", CODES, &elsewhere, &format!("form={form}")).await;
    assert_eq!(forged.status, 403);
    for set in ["", "not-a-set", "01900000-0000-7000-8000-00000000000F"] {
        let fields = [("form", form.as_str()), ("set", set), ("saved", "yes")];
        assert_eq!(
            submit(address, SAVE, &fen, &fields).await.status,
            403,
            "{set}"
        );
    }
    let save_forged = format!("form={form}&set=01900000-0000-7000-8000-00000000000f&saved=yes");
    assert_eq!(
        send(address, "POST", SAVE, &elsewhere, &save_forged)
            .await
            .status,
        403
    );
    // Each refusal names its form's own route: two to make a set, then four to save one.
    let routes = format!("{} {}", [CODES; 2].join(" "), [SAVE; 4].join(" "));
    assert_eq!(refused_routes(&database).await, routes);
    let unknown = [
        ("form", form.as_str()),
        ("set", "01900000-0000-7000-8000-00000000000f"),
        ("saved", "yes"),
    ];
    assert_eq!(
        location(&submit(address, SAVE, &fen, &unknown).await),
        (303, Some(CODES))
    );
}

/// A form posted after its session ended goes to log in, returning to the codes page; an admin has no codes page.
#[tokio::test]
async fn an_ended_session_or_an_admin_makes_no_codes() {
    let (address, database) = serving().await;
    without_codes(&database, FEN).await;
    let ended = started(&database, FEN, true, 0).await;
    let form = form_on(&get(address, CODES, &ended).await.body);
    let end = "UPDATE identity.staff_sessions SET ends_at = now() WHERE staff_id = 3";
    as_db_admin(&database, end).await;
    let late = submit(address, CODES, &ended, &[("form", &form)]).await;
    assert_eq!(
        location(&late),
        (303, Some("/login?next=/settings/recovery-codes"))
    );
    let (admins, _database, cookie, _) = crate::http_tests::logged_in().await;
    assert_eq!(get(admins, CODES, &cookie).await.status, 404);
    assert_eq!(get(admins, "/settings/profile", &cookie).await.status, 200);
}

/// The pages served, with Olu, who has no codes, logged in a moment ago on the codes page: the server, the database,
/// Olu's cookie, and the page's form token.
async fn olu_on_codes() -> (SocketAddr, TestDatabase, String, String) {
    let (address, database) = serving().await;
    without_codes(&database, OLU).await;
    let cookie = started(&database, OLU, true, 0).await;
    let form = form_on(&get(address, CODES, &cookie).await.body);
    (address, database, cookie, form)
}

/// A store that fails answers each codes page and form, and each page that reads the codes, as unavailable.
#[tokio::test]
async fn failing_codes_are_unavailable() {
    let (address, database, cookie, form) = olu_on_codes().await;
    replace(
        &database,
        "staff_make_codes(bytea, bigint, bytea[])",
        "TABLE (set_id uuid, replaced text)",
        "SELECT gen_random_uuid(), 'yes'",
    )
    .await;
    assert_eq!(
        submit(address, CODES, &cookie, &[("form", &form)])
            .await
            .status,
        503
    );
    replace(
        &database,
        "staff_save_codes(bytea, bigint, uuid)",
        "text",
        "SELECT 'yes'",
    )
    .await;
    let fields = [
        ("form", form.as_str()),
        ("set", "01900000-0000-7000-8000-00000000000f"),
        ("saved", "yes"),
    ];
    assert_eq!(submit(address, SAVE, &cookie, &fields).await.status, 503);
    replace(
        &database,
        "staff_codes(bigint)",
        "TABLE (made_at timestamptz, saved_at timestamptz, unused bigint)",
        "SELECT now(), now(), -1::bigint",
    )
    .await;
    for path in [CODES, "/settings/profile", SECURITY] {
        assert_eq!(get(address, path, &cookie).await.status, 503, "{path}");
    }
    assert!(crate::http_tests::reported(
        "could not show a person's codes"
    ));
}

/// A form whose session cannot be read just now is unavailable.
#[tokio::test]
async fn a_codes_form_without_its_session_is_unavailable() {
    let (address, database, cookie, form) = olu_on_codes().await;
    let revoke =
        "REVOKE EXECUTE ON FUNCTION identity.staff_use_session(bytea, text) FROM tetsu_identity";
    as_db_admin(&database, revoke).await;
    let answer = submit(address, CODES, &cookie, &[("form", &form)]).await;
    assert_eq!(answer.status, 503);
    assert!(crate::http_tests::reported(
        "could not change a person's codes"
    ));
}

/// A business's changes are refused to a staff member with no saved codes, who is sent to save them, while their
/// own codes forms work; the change is never made.
#[tokio::test]
async fn staff_without_saved_codes_change_nothing_at_a_business() {
    let (address, database, cookie, form) = olu_on_codes().await;
    let change = [
        ("form", form.as_str()),
        ("staff", "4"),
        ("held", "instructor"),
        ("role", "front_desk"),
    ];
    let role = "/fern-studio/settings/team/role";
    assert_eq!(
        location(&submit(address, role, &cookie, &change).await),
        (303, Some(CODES))
    );
    let held =
        "SELECT count(*) FROM identity.staff_roles WHERE staff_id = 4 AND role_name = 'instructor'";
    assert_eq!(number(&database, held).await, 1);
    assert_eq!(
        submit(address, CODES, &cookie, &[("form", &form)])
            .await
            .status,
        200
    );
}

/// A business's change whose person's codes cannot be read just now is unavailable.
#[tokio::test]
async fn a_business_change_without_readable_codes_is_unavailable() {
    let (address, database, cookie, form) = olu_on_codes().await;
    let revoke = "REVOKE EXECUTE ON FUNCTION identity.staff_codes(bigint) FROM tetsu_identity";
    as_db_admin(&database, revoke).await;
    let change = [
        ("form", form.as_str()),
        ("staff", "4"),
        ("held", "instructor"),
        ("role", "front_desk"),
    ];
    let answer = submit(address, "/fern-studio/settings/team/role", &cookie, &change).await;
    assert_eq!(answer.status, 503);
}
