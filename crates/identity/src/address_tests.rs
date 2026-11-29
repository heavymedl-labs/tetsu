//! A staff member's notification address over Postgres (ADR-0099): who may ask for a code and when, what is stored of
//! it, confirming and removing an address, the limit on codes, who notices reach, and what each step records.

use tetsu_kernel::Address;
use tetsu_postgres::connect;
use tetsu_postgres::test_support::TestDatabase;

use crate::codes_tests::{events, session_in, started};
use crate::join_tests::{actor, as_db_admin, number};
use crate::ports::{AddressStore, LoginStore};
use crate::team_tests::{MAE, OLU, team};
use crate::{
    Accounts, AddressCode, AddressConfirmed, AddressRemoved, AskedAddress, Error,
    NotificationAddress, Session,
};

/// The code an asking sent, which the test needs to type.
fn sent(asked: AskedAddress) -> AddressCode {
    let AskedAddress::Sent(code, _) = asked else {
        panic!("a code went out: {asked:?}");
    };
    code
}

/// The code asking for one to `to` emailed, in the session's name.
async fn code_for(
    staff: &Accounts<impl AddressStore + LoginStore>,
    session: &Session,
    to: &str,
) -> AddressCode {
    sent(
        staff
            .ask_address(session, &email(to), &actor())
            .await
            .expect("asks"),
    )
}

/// A code that is not `code`.
fn other_than(code: &AddressCode) -> AddressCode {
    let other = if code.as_str() == "000000" {
        "000001"
    } else {
        "000000"
    };
    AddressCode::parse(other).expect("a code")
}

/// An address as a page reads it.
fn held(email: Option<&str>, pending: Option<&str>) -> NotificationAddress {
    NotificationAddress {
        email: email.map(str::to_string),
        pending: pending.map(str::to_string),
    }
}

fn email(text: &str) -> Address {
    Address::parse(text).expect("an address")
}

/// One line of text a query answers.
async fn text(database: &TestDatabase, sql: &str) -> Option<String> {
    connect(database)
        .await
        .expect("connects")
        .query_one(sql, &[])
        .await
        .expect("reads")
        .try_get(0)
        .expect("text")
}

/// Each event of a kind's outcome and reason, oldest first.
async fn recorded(database: &TestDatabase, kind: &str) -> Vec<(String, Option<String>)> {
    events(database, kind)
        .await
        .iter()
        .map(|payload| {
            (
                payload["outcome"].as_str().expect("an outcome").to_string(),
                payload["reason"].as_str().map(str::to_string),
            )
        })
        .collect()
}

/// Which of reading, asking, confirming, and removing fail, in that order, for a session.
async fn failing(staff: &Accounts<impl AddressStore>, session: &Session) -> [bool; 4] {
    let code = AddressCode::parse("123456").expect("a code");
    [
        staff.notification_address(session).await.is_err(),
        staff
            .ask_address(session, &email("mae@home.example"), &actor())
            .await
            .is_err(),
        staff
            .confirm_address(session, &code, &actor())
            .await
            .is_err(),
        staff.remove_address(session, &actor()).await.is_err(),
    ]
}

/// A fresh login asks for a code, of which only the hash is kept, for that session alone; typing it confirms the
/// address, and a second confirmed address replaces the first, which is kept for the notice of that change.
#[tokio::test]
async fn a_fresh_login_confirms_an_address_by_its_code() {
    let (staff, database) = team().await;
    let cookie = started(&database, MAE, true, 1).await;
    let session = session_in(&staff, &cookie).await;
    let code = code_for(&staff, &session, "mae@home.example").await;
    let stored = text(
        &database,
        &format!(
            "SELECT encode(code_hash, 'hex') FROM identity.staff_address_codes WHERE staff_id = {MAE}"
        ),
    )
    .await;
    assert_eq!(stored, Some(crate::adapters::postgres::hex(&code.hash())));
    assert_eq!(
        staff.notification_address(&session).await,
        Ok(held(None, Some("mae@home.example")))
    );
    let other = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    assert_eq!(
        staff.notification_address(&other).await,
        Ok(NotificationAddress::default())
    );
    assert_eq!(
        staff.confirm_address(&other, &code, &actor()).await,
        Ok(AddressConfirmed::Spent),
        "another session of theirs cannot use it"
    );
    assert_eq!(
        staff.confirm_address(&session, &code, &actor()).await,
        Ok(AddressConfirmed::Confirmed { replaced: false })
    );
    assert_eq!(
        staff.notification_address(&session).await,
        Ok(held(Some("mae@home.example"), None))
    );
    assert_eq!(
        staff.confirm_address(&session, &code, &actor()).await,
        Ok(AddressConfirmed::Spent),
        "a code is good once"
    );
}

/// A second confirmed address replaces the first, which is kept for the notice of that change, and each typing is
/// recorded with its outcome.
#[tokio::test]
async fn a_new_address_replaces_the_old_one() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    let wrong = AddressCode::parse("123456").expect("a code");
    staff
        .confirm_address(&session, &wrong, &actor())
        .await
        .expect("types");
    for (to, replaced) in [("mae@home.example", false), ("mae@work.example", true)] {
        let code = code_for(&staff, &session, to).await;
        assert_eq!(
            staff.confirm_address(&session, &code, &actor()).await,
            Ok(AddressConfirmed::Confirmed { replaced })
        );
    }
    let retired = text(
        &database,
        &format!("SELECT email FROM identity.staff_address_changes WHERE staff_id = {MAE} AND recipient = 'retired'"),
    )
    .await;
    assert_eq!(retired.as_deref(), Some("mae@home.example"));
    assert_eq!(
        recorded(&database, "identity.address_confirmed").await,
        [
            ("refused".to_string(), Some("spent".to_string())),
            ("changed".to_string(), None),
            ("changed".to_string(), None),
        ]
    );
}

/// No code goes out for a login older than ten minutes, a session joining began, the account's own email in any
/// case, or the address already confirmed.
#[tokio::test]
async fn a_code_goes_only_to_a_new_address_for_a_fresh_login() {
    let (staff, database) = team().await;
    let ask = |session: Session, to: &'static str| {
        let staff = &staff;
        async move {
            staff
                .ask_address(&session, &email(to), &actor())
                .await
                .expect("asks")
        }
    };
    for (proven, minutes) in [(true, 11), (false, 1)] {
        let session = session_in(&staff, &started(&database, MAE, proven, minutes).await).await;
        let asked = ask(session, "mae@home.example").await;
        assert_eq!(asked, AskedAddress::Stale, "{proven} {minutes}");
    }
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    assert_eq!(
        ask(session.clone(), "MAE@Example.com").await,
        AskedAddress::Same
    );
    as_db_admin(
        &database,
        &format!(
            "UPDATE identity.staff SET notification_email = 'mae@home.example' WHERE id = {MAE}"
        ),
    )
    .await;
    assert_eq!(ask(session, "Mae@Home.example").await, AskedAddress::Same);
    let codes = number(
        &database,
        "SELECT count(*) FROM identity.staff_address_codes WHERE code_hash IS NOT NULL",
    )
    .await;
    assert_eq!(codes, 0);
    assert_eq!(
        recorded(&database, "identity.address_code_sent").await,
        [
            ("refused".to_string(), Some("stale".to_string())),
            ("refused".to_string(), Some("stale".to_string())),
            ("refused".to_string(), Some("same".to_string())),
            ("refused".to_string(), Some("same".to_string())),
        ]
    );
}

/// A wrong code counts a try, and the fifth spends the code, so the right one no longer works; a code past its ten
/// minutes is spent too.
#[tokio::test]
async fn a_code_allows_five_wrong_tries_and_ten_minutes() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    let code = code_for(&staff, &session, "mae@home.example").await;
    let wrong = other_than(&code);
    for n in 0..5 {
        assert_eq!(
            staff.confirm_address(&session, &wrong, &actor()).await,
            Ok(AddressConfirmed::Wrong),
            "{n}"
        );
    }
    assert_eq!(
        staff.confirm_address(&session, &code, &actor()).await,
        Ok(AddressConfirmed::Spent)
    );
    assert_eq!(
        staff.notification_address(&session).await,
        Ok(held(None, None)),
        "a spent code is not offered"
    );
    let code = code_for(&staff, &session, "mae@home.example").await;
    as_db_admin(
        &database,
        "UPDATE identity.staff_address_codes SET ends_at = now() - interval '1 second'",
    )
    .await;
    assert_eq!(
        staff.confirm_address(&session, &code, &actor()).await,
        Ok(AddressConfirmed::Spent)
    );
    assert_eq!(
        staff.notification_address(&session).await,
        Ok(NotificationAddress::default())
    );
}

/// Five codes go out in any hour: a new request never resets that count, the sixth says how long until the oldest
/// of them is an hour old, and two requests at once take the last place in turn; another staff member's codes are
/// counted apart.
#[tokio::test]
async fn five_codes_go_out_in_any_hour() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    code_for(&staff, &session, "mae@home.example").await;
    // The first code went 59 minutes ago.
    as_db_admin(
        &database,
        "UPDATE identity.staff_address_codes SET sent_at = ARRAY[now() - interval '59 minutes']",
    )
    .await;
    for _ in 0..3 {
        code_for(&staff, &session, "mae@home.example").await;
    }
    let (to, by) = (email("mae@home.example"), actor());
    let ask = || staff.ask_address(&session, &to, &by);
    let (one, other) = tokio::join!(ask(), ask());
    let mut answers = [one.expect("asks"), other.expect("asks")];
    answers.sort_by_key(|answer| matches!(answer, AskedAddress::Limited(_)));
    let [AskedAddress::Sent(..), AskedAddress::Limited(wait)] = answers else {
        panic!("one takes the last place: {answers:?}");
    };
    assert!(wait.as_secs() > 0 && wait.as_secs() <= 60, "{wait:?}");
    as_db_admin(
        &database,
        "UPDATE identity.staff_address_codes
         SET sent_at = ARRAY[sent_at[1] - interval '2 minutes'] || sent_at[2:]",
    )
    .await;
    code_for(&staff, &session, "mae@home.example").await;
    let olu = session_in(&staff, &started(&database, OLU, true, 1).await).await;
    code_for(&staff, &olu, "olu@home.example").await;
}

/// A fresh login removes an address, which is kept for the notice of that change; an older one, or someone with no
/// address, removes nothing.
#[tokio::test]
async fn a_fresh_login_removes_an_address() {
    let (staff, database) = team().await;
    let fresh = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    let stale = session_in(&staff, &started(&database, MAE, true, 11).await).await;
    assert_eq!(
        staff.remove_address(&fresh, &actor()).await,
        Ok(AddressRemoved::Absent)
    );
    as_db_admin(
        &database,
        &format!(
            "UPDATE identity.staff SET notification_email = 'mae@home.example' WHERE id = {MAE}"
        ),
    )
    .await;
    assert_eq!(
        staff.remove_address(&stale, &actor()).await,
        Ok(AddressRemoved::Stale)
    );
    assert_eq!(
        staff.remove_address(&fresh, &actor()).await,
        Ok(AddressRemoved::Removed)
    );
    assert_eq!(
        staff.notification_address(&fresh).await,
        Ok(NotificationAddress::default())
    );
    let retired = text(
        &database,
        &format!("SELECT email FROM identity.staff_address_changes WHERE staff_id = {MAE} AND recipient = 'retired'"),
    )
    .await;
    assert_eq!(retired.as_deref(), Some("mae@home.example"));
    assert_eq!(
        recorded(&database, "identity.address_removed").await,
        [
            ("refused".to_string(), Some("absent".to_string())),
            ("refused".to_string(), Some("stale".to_string())),
            ("changed".to_string(), None),
        ]
    );
}

/// A notice of a change of address reaches the account's email and the addresses that change reached, as they were
/// then, whatever the address is now; any other notice reaches the account's email and the confirmed address. Each
/// comes with the role that keys it.
#[tokio::test]
async fn notices_reach_the_addresses_each_event_reached() {
    let (_, database) = team().await;
    as_db_admin(
        &database,
        &format!(
            "UPDATE identity.staff SET notification_email = 'mae@now.example' WHERE id = {MAE};
             INSERT INTO identity.staff_address_changes (staff_id, changed_at, recipient, email) VALUES
               ({MAE}, '2026-11-28 10:00:00+00', 'notify', 'mae@then.example'),
               ({MAE}, '2026-11-28 10:00:00+00', 'retired', 'mae@old.example'),
               ({MAE}, '2026-11-27 10:00:00+00', 'retired', 'mae@older.example')"
        ),
    )
    .await;
    let client = connect(&database).await.expect("connects");
    let told = |at: &'static str| {
        let client = &client;
        async move {
            let rows = client
                .query(
                    "SELECT recipient || ' ' || email FROM identity.staff_recipients($1, $2::text::timestamptz)",
                    &[&MAE, &at],
                )
                .await
                .expect("reads");
            let mut told: Vec<String> = rows
                .iter()
                .map(|row| row.try_get(0).expect("a recipient"))
                .collect();
            told.sort();
            told
        }
    };
    assert_eq!(
        told("2026-11-28 10:00:00+00").await,
        [
            "account mae@example.com",
            "notify mae@then.example",
            "retired mae@old.example",
        ]
    );
    assert_eq!(
        told("2026-11-28 11:00:00+00").await,
        ["account mae@example.com", "notify mae@now.example"]
    );
}

/// The page's reading answers only for a live session of the staff member it names, never another's.
#[tokio::test]
async fn an_address_is_read_only_through_its_own_session() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    as_db_admin(
        &database,
        &format!(
            "UPDATE identity.staff SET notification_email = 'olu@home.example' WHERE id = {OLU}"
        ),
    )
    .await;
    let token = crate::adapters::postgres::hex(&session.hash);
    let answered = number(
        &database,
        &format!("SELECT count(*) FROM identity.staff_address(decode('{token}', 'hex'), {OLU})"),
    )
    .await;
    assert_eq!(answered, 0);
    assert_eq!(
        staff.notification_address(&session).await,
        Ok(NotificationAddress::default())
    );
}

/// Each step fails as its storage does.
#[tokio::test]
async fn the_address_fails_as_its_storage_does() {
    for function in [
        "staff_address(bytea, bigint)",
        "staff_begin_address(bytea, bigint, text, bytea)",
        "staff_confirm_address(bytea, bigint, bytea)",
        "staff_remove_address(bytea, bigint)",
    ] {
        let (staff, database) = team().await;
        let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
        as_db_admin(
            &database,
            &format!("REVOKE EXECUTE ON FUNCTION identity.{function} FROM tetsu_identity"),
        )
        .await;
        let failed = failing(&staff, &session).await;
        let at = [
            "staff_address(",
            "staff_begin",
            "staff_confirm",
            "staff_remove",
        ]
        .iter()
        .position(|name| function.starts_with(name))
        .expect("a function");
        let expected: Vec<bool> = (0..4).map(|n| n == at).collect();
        assert_eq!(failed.to_vec(), expected, "{function}");
    }
}

/// Asking fails without a secure random source, for the code or for the key its email goes under, sending nothing.
#[tokio::test]
async fn asking_needs_a_secure_random_source() {
    let (_, database) = team().await;
    let session = {
        let staff = crate::postgres_staff_store(crate::join_tests::app_pool(&database));
        session_in(&staff, &started(&database, MAE, true, 1).await).await
    };
    let no_code: crate::domain::Fill = |_| Err(getrandom::Error::UNSUPPORTED);
    // A source that fails only for the mail key fails the asking too, sending nothing.
    let no_key: crate::domain::Fill = |bytes| {
        if bytes.len() == 16 {
            return Err(getrandom::Error::UNSUPPORTED);
        }
        bytes.fill(0);
        Ok(())
    };
    for fill in [no_code, no_key] {
        let failing = Accounts::with_fill(
            crate::adapters::postgres::PostgresStaff::new(crate::join_tests::app_pool(&database)),
            fill,
        );
        let asked = failing
            .ask_address(&session, &email("mae@home.example"), &actor())
            .await;
        assert!(matches!(asked, Err(Error::Unavailable(_))));
    }
}

/// Confirming, replacing, and removing an address are told to the account's email, the address confirmed, and any
/// address the change retired, as they were at the change however late the notice goes, each under a key of its own.
#[tokio::test]
async fn each_change_of_address_is_told_everywhere_it_reaches() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    let (dispatcher, mailer) = crate::http_tests::told(&database).await;
    // The first change's notice goes only after the second change, and still reaches the addresses it reached.
    for to in ["mae@home.example", "mae@work.example"] {
        let code = code_for(&staff, &session, to).await;
        staff
            .confirm_address(&session, &code, &actor())
            .await
            .expect("confirms");
    }
    dispatcher.deliver_due().await.expect("delivers");
    staff
        .remove_address(&session, &actor())
        .await
        .expect("removes");
    dispatcher.deliver_due().await.expect("delivers");
    let sent = mailer.0.lock().expect("a lock").clone();
    let mut told: Vec<(&str, &str)> = sent
        .iter()
        .map(|message| (message.subject(), message.to().as_str()))
        .collect();
    told.sort_unstable();
    let confirmed = "A notification address was set on your Tetsu account";
    let dropped = "The notification address was removed from your Tetsu account";
    assert_eq!(
        told,
        [
            (confirmed, "mae@example.com"),
            (confirmed, "mae@example.com"),
            (confirmed, "mae@home.example"),
            (confirmed, "mae@home.example"),
            (confirmed, "mae@work.example"),
            (dropped, "mae@example.com"),
            (dropped, "mae@work.example"),
        ]
    );
    let mut keys: Vec<&str> = sent.iter().map(tetsu_kernel::Message::key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), sent.len(), "each notice has a key of its own");
}

/// An answer of the wrong shape from any step is a storage failure, so the page says it is unavailable rather than
/// guessing.
#[tokio::test]
async fn an_answer_of_the_wrong_shape_fails_each_step() {
    for (function, returns, body) in [
        (
            "staff_begin_address(bytea, bigint, text, bytea)",
            "TABLE (outcome text, wait bigint)",
            "SELECT 'odd'::text, NULL::bigint",
        ),
        (
            "staff_confirm_address(bytea, bigint, bytea)",
            "TABLE (outcome text, replaced boolean)",
            "SELECT 'odd'::text, FALSE",
        ),
        (
            "staff_remove_address(bytea, bigint)",
            "text",
            "SELECT 'odd'::text",
        ),
        (
            "staff_remove_address(bytea, bigint)",
            "boolean",
            "SELECT TRUE",
        ),
    ] {
        let (staff, database) = team().await;
        let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
        crate::join_tests::replace(&database, function, returns, body).await;
        let failed = failing(&staff, &session).await;
        assert_eq!(
            failed.iter().filter(|failed| **failed).count(),
            1,
            "{function}"
        );
    }
}

/// A code taken back because it could not be emailed is not offered, and still counts against the hour, so asking
/// again is limited however the mail answers.
#[tokio::test]
async fn a_withdrawn_code_is_not_offered_but_counts() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    for _ in 0..5 {
        let code = code_for(&staff, &session, "mae@home.example").await;
        staff
            .withdraw_code(&session, &code, &actor())
            .await
            .expect("withdraws");
        assert_eq!(
            staff.notification_address(&session).await,
            Ok(held(None, None))
        );
    }
    let withdrawn: Vec<String> = recorded(&database, "identity.address_code_withdrawn")
        .await
        .into_iter()
        .map(|(outcome, _)| outcome)
        .collect();
    assert_eq!(withdrawn, ["changed"; 5]);
    let asked = staff
        .ask_address(&session, &email("mae@home.example"), &actor())
        .await
        .expect("asks");
    assert!(matches!(asked, AskedAddress::Limited(_)), "{asked:?}");
}

/// A disabled staff member's session that has not ended yet can ask for no code, type none, and remove nothing.
#[tokio::test]
async fn a_disabled_staff_member_changes_nothing() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    let code = code_for(&staff, &session, "mae@home.example").await;
    as_db_admin(
        &database,
        &format!(
            "UPDATE identity.staff SET disabled_at = now(), notification_email = 'mae@old.example'
             WHERE id = {MAE}"
        ),
    )
    .await;
    assert_eq!(
        staff
            .ask_address(&session, &email("mae@work.example"), &actor())
            .await,
        Ok(AskedAddress::Stale)
    );
    assert_eq!(
        staff.confirm_address(&session, &code, &actor()).await,
        Ok(AddressConfirmed::Spent)
    );
    assert_eq!(
        staff.remove_address(&session, &actor()).await,
        Ok(AddressRemoved::Stale)
    );
}

/// Taking back a code that is not out takes nothing and records so, and an answer of the wrong shape is a storage
/// failure.
#[tokio::test]
async fn withdrawing_takes_only_the_code_out() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 1).await).await;
    let code = AddressCode::parse("123456").expect("a code");
    staff
        .withdraw_code(&session, &code, &actor())
        .await
        .expect("withdraws");
    assert_eq!(
        recorded(&database, "identity.address_code_withdrawn").await,
        [("unchanged".to_string(), None)]
    );
    crate::join_tests::replace(
        &database,
        "staff_withdraw_code(bytea, bigint, bytea)",
        "text",
        "SELECT 'odd'::text",
    )
    .await;
    // A fresh pool, whose statements were not prepared against the function as it was.
    let fresh = crate::postgres_staff_store(crate::join_tests::app_pool(&database));
    let failed = fresh.withdraw_code(&session, &code, &actor()).await;
    assert!(
        matches!(&failed, Err(Error::Storage(why)) if why.contains("deserializing")),
        "{failed:?}"
    );
}
