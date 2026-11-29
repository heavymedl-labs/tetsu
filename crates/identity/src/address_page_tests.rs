//! A staff member's notification address page over HTTP (ADR-0099), against a real database: who sees which form,
//! asking for a code and the email it sends, typing it, removing the address, and what each answer says.

use std::net::SocketAddr;
use std::sync::atomic::Ordering;

use tetsu_postgres::test_support::TestDatabase;

use crate::codes_page_tests::refused_routes;
use crate::codes_tests::{started, without_codes};
use crate::http_tests::{Posted, Reply, form_on, get, send};
use crate::join_tests::as_db_admin;
use crate::team_page_tests::{serving, submit};
use crate::team_tests::MAE;

const PAGE: &str = "/settings/notification-address";
const CONFIRM_PATH: &str = "/settings/notification-address/confirm";
const REMOVE_PATH: &str = "/settings/notification-address/remove";

/// Mae's cookie for a session a passkey proved `minutes` ago, and the form token her page carries.
async fn mae(address: SocketAddr, database: &TestDatabase, minutes: i64) -> (String, String) {
    let cookie = started(database, MAE, true, minutes).await;
    let shown = get(address, PAGE, &cookie).await;
    assert_eq!(shown.status, 200, "{}", shown.body);
    let form = form_on(&shown.body);
    (cookie, form)
}

/// Posts one of the page's forms, and says where its answer sends the browser.
async fn post(
    address: SocketAddr,
    path: &str,
    by: (&str, &str),
    fields: &[(&str, &str)],
) -> String {
    let (cookie, form) = by;
    let mut all = vec![("form", form)];
    all.extend_from_slice(fields);
    let reply = submit(address, path, cookie, &all).await;
    assert_eq!(reply.status, 303, "{}", reply.body);
    location(&reply)
}

fn location(reply: &Reply) -> String {
    reply.header("location").unwrap_or_default().to_string()
}

fn said(word: &str) -> String {
    format!("{PAGE}?said={word}")
}

/// The six digits the last email sent carries.
fn emailed_code(posted: &Posted) -> String {
    let sent = posted.sent.lock().expect("records");
    let text = sent.last().expect("an email").text().to_string();
    text.split(" is ")
        .nth(1)
        .and_then(|rest| rest.get(..6))
        .expect("a code")
        .to_string()
}

/// A fresh login asks for a code, which goes by email to the new address alone; the page then asks for it, and
/// typing it confirms the address, which the page and Security show.
#[tokio::test]
async fn a_code_emailed_and_typed_sets_the_address() {
    let (address, database, posted) = serving().await;
    let (cookie, form) = mae(address, &database, 1).await;
    let by = (cookie.as_str(), form.as_str());
    let shown = get(address, PAGE, &cookie).await.body;
    assert!(
        shown.contains(">None<") && shown.contains("Send code"),
        "{shown}"
    );
    let asked = post(address, PAGE, by, &[("email", "mae@home.example")]).await;
    assert_eq!(asked, said("sent"));
    {
        let sent = posted.sent.lock().expect("records");
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].to().as_str(), "mae@home.example");
        assert_eq!(sent[0].subject(), "Your Tetsu code");
    }
    let shown = get(address, &said("sent"), &cookie).await.body;
    assert!(
        shown.contains("Code sent to mae@home.example")
            && shown.contains("We emailed a code to that address."),
        "{shown}"
    );
    let code = emailed_code(&posted);
    let spaced = format!("{} {}", &code[..3], &code[3..]);
    let confirmed = post(
        address,
        &format!("{PAGE}/confirm"),
        by,
        &[("code", &spaced)],
    )
    .await;
    assert_eq!(confirmed, said("confirmed"));
    let shown = get(address, &said("confirmed"), &cookie).await.body;
    assert!(
        shown.contains("mae@home.example")
            && !shown.contains("Code sent to")
            && shown.contains("Notices now reach this address too."),
        "{shown}"
    );
    let security = get(address, "/settings/security", &cookie).await.body;
    assert!(
        security.contains("Notification address")
            && security.contains("mae@home.example")
            && security.contains(r#"href="/settings/notification-address""#),
        "{security}"
    );
}

/// Each answer that sets nothing says why: an address that is not one, the account's own, a wrong or spent code,
/// a code that could not be emailed, or five codes this hour.
#[tokio::test]
async fn each_refusal_says_why() {
    let (address, database, posted) = serving().await;
    let (cookie, form) = mae(address, &database, 1).await;
    let by = (cookie.as_str(), form.as_str());
    let confirm = format!("{PAGE}/confirm");
    for (path, fields, word) in [
        (PAGE, [("email", "not an address")], "invalid"),
        (PAGE, [("email", "MAE@example.com")], "same"),
        (confirm.as_str(), [("code", "123456")], "spent"),
        (confirm.as_str(), [("code", "12ab56")], "wrong"),
    ] {
        assert_eq!(post(address, path, by, &fields).await, said(word), "{word}");
    }
    for (refusing, word) in [
        (&posted.failing, "unsent"),
        (&posted.withholding, "withheld"),
    ] {
        refusing.store(true, Ordering::SeqCst);
        let unsent = post(address, PAGE, by, &[("email", "mae@home.example")]).await;
        assert_eq!(unsent, said(word));
        // A code that did not go is not offered.
        let shown = get(address, &said(word), &cookie).await.body;
        assert!(!shown.contains("Code sent to"), "{shown}");
        refusing.store(false, Ordering::SeqCst);
    }
    let code = {
        assert_eq!(
            post(address, PAGE, by, &[("email", "mae@home.example")]).await,
            said("sent")
        );
        emailed_code(&posted)
    };
    let wrong = if code == "000000" { "000001" } else { "000000" };
    assert_eq!(
        post(address, &confirm, by, &[("code", wrong)]).await,
        said("wrong")
    );
    // Codes that did not go count against the hour too, so two more go before the limit.
    for _ in 0..2 {
        post(address, PAGE, by, &[("email", "mae@home.example")]).await;
    }
    assert_eq!(
        post(address, PAGE, by, &[("email", "mae@home.example")]).await,
        said("limited")
    );
}

/// Each word a form returns with is said on the page, and a word none returns says nothing.
#[tokio::test]
async fn each_word_is_said() {
    let (address, database, _) = serving().await;
    let (cookie, _) = mae(address, &database, 1).await;
    for word in [
        "invalid",
        "same",
        "spent",
        "wrong",
        "unsent",
        "limited",
        "removed",
        "stale",
        "absent",
        "sent",
        "confirmed",
        "withheld",
    ] {
        let body = get(address, &said(word), &cookie).await.body;
        assert!(body.contains(r#"id="tetsu-said" role="status""#), "{word}");
    }
    let body = get(address, &said("nonsense"), &cookie).await.body;
    assert!(!body.contains(r#"id="tetsu-said" role="status""#));
}

/// A login older than ten minutes is asked to log in again and offered no form, and one sent anyway changes
/// nothing; a fresh one removes the address.
#[tokio::test]
async fn changes_need_a_fresh_login() {
    let (address, database, posted) = serving().await;
    as_db_admin(
        &database,
        &format!(
            "UPDATE identity.staff SET notification_email = 'mae@home.example' WHERE id = {MAE}"
        ),
    )
    .await;
    let (cookie, form) = mae(address, &database, 11).await;
    let stale = (cookie.as_str(), form.as_str());
    let shown = get(address, PAGE, &cookie).await.body;
    assert!(
        shown.contains("To change where notices go, log in again.")
            && !shown.contains("Send code")
            && !shown.contains(">Remove<"),
        "{shown}"
    );
    assert_eq!(
        post(address, PAGE, stale, &[("email", "mae@work.example")]).await,
        said("stale")
    );
    assert_eq!(
        post(address, &format!("{PAGE}/remove"), stale, &[]).await,
        said("stale")
    );
    assert!(posted.sent.lock().expect("records").is_empty());
    let (cookie, form) = mae(address, &database, 1).await;
    let fresh = (cookie.as_str(), form.as_str());
    assert!(get(address, PAGE, &cookie).await.body.contains(">Remove<"));
    assert_eq!(
        post(address, &format!("{PAGE}/remove"), fresh, &[]).await,
        said("removed")
    );
    let security = get(address, "/settings/security", &cookie).await.body;
    assert!(security.contains(">None<"), "{security}");
    assert_eq!(
        post(address, &format!("{PAGE}/remove"), fresh, &[]).await,
        said("absent")
    );
}

/// Someone logged out is sent to log in, and someone with no saved codes is sent to save them first, from the page
/// and its forms.
#[tokio::test]
async fn the_page_needs_a_session_saved_codes_and_storage() {
    let (address, database, _) = serving().await;
    let out = get(address, PAGE, "").await;
    assert_eq!(out.status, 303);
    assert!(location(&out).contains("/login"), "{}", location(&out));
    let (cookie, form) = mae(address, &database, 1).await;
    without_codes(&database, MAE).await;
    let page = get(address, PAGE, &cookie).await;
    assert_eq!(location(&page), "/settings/recovery-codes");
    let reply = submit(
        address,
        PAGE,
        &cookie,
        &[("form", &form), ("email", "mae@home.example")],
    )
    .await;
    assert_eq!(location(&reply), "/settings/recovery-codes");
}

/// The page and each of its forms are unavailable when their storage fails.
#[tokio::test]
async fn the_page_is_unavailable_when_its_storage_fails() {
    {
        let (address, database, _) = serving().await;
        let (cookie, form) = mae(address, &database, 1).await;
        as_db_admin(
            &database,
            "REVOKE EXECUTE ON FUNCTION identity.staff_address(bytea, bigint) FROM tetsu_identity",
        )
        .await;
        assert_eq!(get(address, PAGE, &cookie).await.status, 503);
        assert_eq!(
            get(address, "/settings/security", &cookie).await.status,
            503
        );
        for (function, path, fields) in [
            ("staff_remove_address(bytea, bigint)", "/remove", None),
            (
                "staff_begin_address(bytea, bigint, text, bytea)",
                "",
                Some(("email", "mae@home.example")),
            ),
            (
                "staff_confirm_address(bytea, bigint, bytea)",
                "/confirm",
                Some(("code", "123456")),
            ),
        ] {
            as_db_admin(
                &database,
                &format!("REVOKE EXECUTE ON FUNCTION identity.{function} FROM tetsu_identity"),
            )
            .await;
            let mut all = vec![("form", form.as_str())];
            all.extend(fields);
            let reply = submit(address, &format!("{PAGE}{path}"), &cookie, &all).await;
            assert_eq!(reply.status, 503, "{function}");
        }
    }
}

/// A staff member's Security page whose sessions cannot be read is unavailable, as it was before it named an address.
#[tokio::test]
async fn security_is_unavailable_when_sessions_cannot_be_read() {
    let (address, database, _) = serving().await;
    let (cookie, _) = mae(address, &database, 1).await;
    as_db_admin(
        &database,
        "REVOKE EXECUTE ON FUNCTION identity.staff_sessions_of(bytea) FROM tetsu_identity",
    )
    .await;
    assert_eq!(
        get(address, "/settings/security", &cookie).await.status,
        503
    );
}

/// A code asked for while the login was fresh can still be typed once it is not: the page offers the code form, and
/// not "Log in again", which would end the session the code is bound to, and typing the code confirms the address.
#[tokio::test]
async fn a_code_asked_for_fresh_can_be_typed_later() {
    let (address, database, posted) = serving().await;
    let (cookie, form) = mae(address, &database, 1).await;
    let by = (cookie.as_str(), form.as_str());
    assert_eq!(
        post(address, PAGE, by, &[("email", "mae@home.example")]).await,
        said("sent")
    );
    as_db_admin(
        &database,
        &format!(
            "UPDATE identity.staff_sessions SET proven_at = proven_at - interval '20 minutes'
             WHERE staff_id = {MAE}"
        ),
    )
    .await;
    let shown = get(address, PAGE, &cookie).await.body;
    assert!(
        shown.contains("Code sent to mae@home.example")
            && !shown.contains("To change where notices go, log in again.")
            && !shown.contains("Send code"),
        "{shown}"
    );
    let code = emailed_code(&posted);
    assert_eq!(
        post(address, &format!("{PAGE}/confirm"), by, &[("code", &code)]).await,
        said("confirmed")
    );
}

/// A form from elsewhere is refused, and recorded under its own route.
#[tokio::test]
async fn a_forged_form_is_refused_under_its_route() {
    let (address, database, _) = serving().await;
    let (cookie, form) = mae(address, &database, 1).await;
    let elsewhere = [
        ("Origin", "https://evil.example"),
        ("Cookie", cookie.as_str()),
        ("Content-Type", "application/x-www-form-urlencoded"),
    ];
    let routes = [PAGE, CONFIRM_PATH, REMOVE_PATH];
    for route in routes {
        let reply = send(address, "POST", route, &elsewhere, &format!("form={form}")).await;
        assert_eq!(reply.status, 403, "{route}");
    }
    assert_eq!(refused_routes(&database).await, routes.join(" "));
}

/// A code that could not be emailed and cannot be taken back leaves the page unavailable rather than saying nothing.
#[tokio::test]
async fn a_code_that_cannot_be_taken_back_is_unavailable() {
    let (address, database, posted) = serving().await;
    let (cookie, form) = mae(address, &database, 1).await;
    posted.failing.store(true, Ordering::SeqCst);
    as_db_admin(
        &database,
        "REVOKE EXECUTE ON FUNCTION identity.staff_withdraw_code(bytea, bigint, bytea) FROM tetsu_identity",
    )
    .await;
    let fields = [("form", form.as_str()), ("email", "mae@home.example")];
    assert_eq!(submit(address, PAGE, &cookie, &fields).await.status, 503);
}

/// An address that is not one, or a wrong code, marks its own field as invalid and points it to the sentence saying
/// why.
#[tokio::test]
async fn a_refused_field_points_to_why() {
    let (address, database, _) = serving().await;
    let (cookie, form) = mae(address, &database, 1).await;
    let by = (cookie.as_str(), form.as_str());
    let invalid = get(address, &said("invalid"), &cookie).await.body;
    let marked = r#"aria-invalid="true" aria-describedby="tetsu-said""#;
    assert!(
        invalid.matches(marked).count() == 1 && invalid.contains(r#"id="tetsu-said""#),
        "{invalid}"
    );
    post(address, PAGE, by, &[("email", "mae@home.example")]).await;
    let wrong = get(address, &said("wrong"), &cookie).await.body;
    let code_field = wrong.split(r#"id="code""#).nth(1).expect("a code field");
    let code_field = code_field.split('>').next().expect("its tag");
    assert!(code_field.contains(marked), "{code_field}");
}
