//! A staff member's recovery codes over Postgres (ADR-0041, ADR-0097): who may make a set and when, what is stored
//! of it, saving it, and what each step records.

use serde_json::Value;
use tetsu_postgres::connect;
use tetsu_postgres::test_support::TestDatabase;

use crate::adapters::postgres::{PostgresStaff, hex};
use crate::join_tests::{actor, app_pool, as_db_admin, number, replace};
use crate::ports::CodeStore;
use crate::team_tests::{MAE, OLU, team};
use crate::{Accounts, Error, Realm, Session, SessionId};

/// A live session for `staff`, as a login (`proven`) or a join started it, `minutes` ago, and the cookie its
/// browser sends.
pub(crate) async fn started(
    database: &TestDatabase,
    staff: i64,
    proven: bool,
    minutes: i64,
) -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("random bytes");
    let token = hex(&bytes);
    as_db_admin(
        database,
        &format!(
            "SELECT identity.staff_start_session(sha256(decode('{token}', 'hex')), 'staff', {staff}, {proven});
             UPDATE identity.staff_sessions
             SET started_at = started_at - interval '{minutes} minutes',
                 proven_at = proven_at - interval '{minutes} minutes'
             WHERE token_hash = sha256(decode('{token}', 'hex'))"
        ),
    )
    .await;
    format!("{}={token}", Realm::Staff.cookie_name())
}

/// The session a cookie names, as a request would find it.
pub(crate) async fn session_in(
    staff: &Accounts<impl crate::ports::LoginStore>,
    cookie: &str,
) -> Session {
    staff
        .session([cookie])
        .await
        .expect("reads")
        .expect("a live session")
}

/// Takes away a staff member's saved set, as for someone who joined before codes.
pub(crate) async fn without_codes(database: &TestDatabase, staff: i64) {
    as_db_admin(
        database,
        &format!("DELETE FROM identity.staff_code_sets WHERE staff_id = {staff}"),
    )
    .await;
}

/// Each stored code's hash for a staff member, in hex, sorted.
async fn stored(database: &TestDatabase, staff: i64) -> Vec<String> {
    let client = connect(database).await.expect("connects");
    let rows = client
        .query(
            "SELECT encode(code_hash, 'hex') FROM identity.staff_recovery_codes WHERE staff_id = $1 ORDER BY 1",
            &[&staff],
        )
        .await
        .expect("reads");
    rows.iter()
        .map(|row| row.try_get(0).expect("a hash"))
        .collect()
}

/// Each event of a kind's payload, oldest first, from Tetsu's record.
pub(crate) async fn events(database: &TestDatabase, kind: &str) -> Vec<Value> {
    let client = connect(database).await.expect("connects");
    let rows = client
        .query(
            "SELECT payload::text FROM identity.outbox_global WHERE event_type = $1 ORDER BY occurred_at, id",
            &[&kind],
        )
        .await
        .expect("reads");
    rows.iter()
        .map(|row| serde_json::from_str(row.try_get(0).expect("a payload")).expect("JSON"))
        .collect()
}

/// A fresh login makes ten codes, of which only their hashes are stored, unsaved until the person says so; saving
/// names the set shown, once.
#[tokio::test]
async fn a_fresh_login_makes_ten_codes_stored_as_hashes() {
    let (staff, database) = team().await;
    without_codes(&database, OLU).await;
    let session = session_in(&staff, &started(&database, OLU, true, 0).await).await;
    assert_eq!(staff.codes(&session).await, Ok(None));
    let made = staff
        .make_codes(&session, &actor())
        .await
        .expect("makes")
        .expect("may make");
    assert_eq!(made.codes.len(), 10);
    assert!(!made.replaced);
    let mut hashes: Vec<String> = made.codes.iter().map(|code| hex(&code.hash())).collect();
    hashes.sort();
    hashes.dedup();
    assert_eq!(stored(&database, OLU).await, hashes);
    let set = staff.codes(&session).await.expect("reads").expect("a set");
    assert_eq!((set.saved, set.unused), (false, 10));
    let other = SessionId::parse("01900000-0000-7000-8000-00000000000f").unwrap();
    assert_eq!(
        staff.save_codes(&session, &other, &actor()).await,
        Ok(false)
    );
    assert_eq!(
        staff.save_codes(&session, &made.set, &actor()).await,
        Ok(true)
    );
    assert_eq!(
        staff.save_codes(&session, &made.set, &actor()).await,
        Ok(false)
    );
    let set = staff.codes(&session).await.expect("reads").expect("a set");
    assert!(set.saved);
    let made_events = events(&database, "identity.recovery_codes_made").await;
    assert_eq!(made_events.len(), 1);
    assert_eq!(made_events[0]["staff_id"], OLU);
    assert_eq!(made_events[0]["outcome"], "changed");
    assert_eq!(made_events[0]["replaced"], false);
    let saved: Vec<Value> = events(&database, "identity.recovery_codes_saved")
        .await
        .into_iter()
        .map(|event| event["outcome"].clone())
        .collect();
    assert_eq!(saved, ["unchanged", "changed", "unchanged"]);
    let text = serde_json::to_string(&made_events).unwrap();
    for code in &made.codes {
        let grouped = code.grouped();
        assert!(!text.contains(&grouped) && !text.contains(&grouped.replace('-', "")));
    }
}

/// A new set replaces the old one whole, and says it replaced a saved set.
#[tokio::test]
async fn a_new_set_replaces_the_old_one() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, MAE, true, 9).await).await;
    let first = staff.make_codes(&session, &actor()).await.unwrap().unwrap();
    assert!(first.replaced);
    let second = staff.make_codes(&session, &actor()).await.unwrap().unwrap();
    assert!(!second.replaced, "the first set was never saved");
    assert_ne!(first.set, second.set);
    let kept = stored(&database, MAE).await;
    assert_eq!(kept.len(), 10);
    assert!(
        first
            .codes
            .iter()
            .all(|code| !kept.contains(&hex(&code.hash())))
    );
    assert_eq!(
        staff.save_codes(&session, &first.set, &actor()).await,
        Ok(false)
    );
    let others = number(
        &database,
        "SELECT count(*) FROM identity.staff_recovery_codes WHERE staff_id <> 2",
    )
    .await;
    assert_eq!(others, 0, "no one else held codes, only saved sets");
}

/// The session joining began may make a first set for ten minutes, and never once a set is saved; a login older
/// than ten minutes may make none. A refusal stores nothing, and records why.
#[tokio::test]
async fn only_a_new_join_or_a_fresh_login_may_make_codes() {
    let (staff, database) = team().await;
    without_codes(&database, OLU).await;
    let joined = session_in(&staff, &started(&database, OLU, false, 9).await).await;
    let late = session_in(&staff, &started(&database, OLU, false, 11).await).await;
    let stale = session_in(&staff, &started(&database, OLU, true, 11).await).await;
    for session in [&late, &stale] {
        assert_eq!(staff.make_codes(session, &actor()).await, Ok(None));
    }
    assert_eq!(stored(&database, OLU).await, Vec::<String>::new());
    let made = staff.make_codes(&joined, &actor()).await.unwrap().unwrap();
    let again = staff.make_codes(&joined, &actor()).await.unwrap().unwrap();
    assert_eq!(
        staff.save_codes(&joined, &again.set, &actor()).await,
        Ok(true)
    );
    assert_eq!(staff.make_codes(&joined, &actor()).await, Ok(None));
    assert_ne!(made.set, again.set);
    let outcomes: Vec<(Value, Value)> = events(&database, "identity.recovery_codes_made")
        .await
        .into_iter()
        .map(|event| (event["outcome"].clone(), event["reason"].clone()))
        .collect();
    let refused = (Value::from("refused"), Value::from("stale"));
    let changed = (Value::from("changed"), Value::Null);
    assert_eq!(
        outcomes,
        [
            refused.clone(),
            refused.clone(),
            changed.clone(),
            changed,
            refused
        ]
    );
}

/// A session makes and saves only its own staff member's codes, never once its staff member is disabled, its
/// session has ended, or with anything but ten codes.
#[tokio::test]
async fn codes_are_only_the_sessions_own() {
    let (staff, database) = team().await;
    let olu = session_in(&staff, &started(&database, OLU, true, 0).await).await;
    let mae = session_in(&staff, &started(&database, MAE, true, 0).await).await;
    let theirs = staff.make_codes(&mae, &actor()).await.unwrap().unwrap();
    assert_eq!(
        staff.save_codes(&olu, &theirs.set, &actor()).await,
        Ok(false)
    );
    let store = PostgresStaff::new(app_pool(&database));
    for count in [9, 11] {
        let hashes = vec![[count; 32]; usize::from(count)];
        assert_eq!(store.make_codes(&olu, &hashes, &actor()).await, Ok(None));
    }
    let mut forged = olu.clone();
    forged.admin = crate::AccountId::new(MAE);
    assert_eq!(
        store.make_codes(&forged, &[[1; 32]; 10], &actor()).await,
        Ok(None)
    );
    assert_eq!(
        staff.save_codes(&forged, &theirs.set, &actor()).await,
        Ok(false)
    );
    as_db_admin(
        &database,
        &format!("UPDATE identity.staff SET disabled_at = now() WHERE id = {OLU}"),
    )
    .await;
    assert_eq!(
        store.make_codes(&olu, &[[2; 32]; 10], &actor()).await,
        Ok(None)
    );
    as_db_admin(
        &database,
        "UPDATE identity.staff_sessions SET ends_at = now()",
    )
    .await;
    assert_eq!(
        staff.save_codes(&mae, &theirs.set, &actor()).await,
        Ok(false)
    );
    assert_eq!(stored(&database, OLU).await, Vec::<String>::new());
}

/// Making codes without a secure random source, or over a store that fails, is an error, and stores nothing.
#[tokio::test]
async fn failing_to_make_codes_is_an_error() {
    let (_, database) = team().await;
    let session = {
        let staff = crate::postgres_staff_store(app_pool(&database));
        session_in(&staff, &started(&database, OLU, true, 0).await).await
    };
    let unrandom = Accounts::with_fill(PostgresStaff::new(app_pool(&database)), |_| {
        Err(getrandom::Error::UNSUPPORTED)
    });
    assert!(matches!(
        unrandom.make_codes(&session, &actor()).await,
        Err(Error::Unavailable(_))
    ));
    replace(
        &database,
        "staff_make_codes(bytea, bigint, bytea[])",
        "TABLE (set_id uuid, replaced text)",
        "SELECT gen_random_uuid(), 'yes'",
    )
    .await;
    let staff = crate::postgres_staff_store(app_pool(&database));
    assert!(matches!(
        staff.make_codes(&session, &actor()).await,
        Err(Error::Storage(_))
    ));
    replace(
        &database,
        "staff_codes(bigint)",
        "TABLE (made_at timestamptz, saved_at timestamptz, unused bigint)",
        "SELECT now(), now(), -1::bigint",
    )
    .await;
    assert!(matches!(
        staff.codes(&session).await,
        Err(Error::Storage(_))
    ));
    replace(
        &database,
        "staff_save_codes(bytea, bigint, uuid)",
        "text",
        "SELECT 'yes'",
    )
    .await;
    let set = SessionId::parse("01900000-0000-7000-8000-00000000000f").unwrap();
    assert!(matches!(
        staff.save_codes(&session, &set, &actor()).await,
        Err(Error::Storage(_))
    ));
    assert_eq!(stored(&database, OLU).await, Vec::<String>::new());
}

/// Codes that cannot be read just now are an error.
#[tokio::test]
async fn codes_that_cannot_be_read_are_an_error() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, OLU, true, 0).await).await;
    let revoke = "REVOKE EXECUTE ON FUNCTION identity.staff_codes(bigint) FROM tetsu_identity";
    as_db_admin(&database, revoke).await;
    assert!(staff.codes(&session).await.is_err());
}

/// Returns once `count` statements in the database wait on a lock, polling for at most five seconds.
pub(crate) async fn waiting_on_locks(database: &TestDatabase, count: i64) {
    let client = connect(database).await.expect("connects");
    let waiting = "SELECT count(*) FROM pg_stat_activity
                   WHERE datname = current_database() AND wait_event_type = 'Lock'";
    for _ in 0..500 {
        let row = client.query_one(waiting, &[]).await.expect("reads");
        if row.try_get::<_, i64>(0).expect("a count") >= count {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("{count} statements never waited on a lock");
}

/// Two sets made at once for one person wait for each other, so the second replaces the first whole, even when the
/// second begins while the first is still open:
/// ten codes are stored, all of the set that saving names.
#[tokio::test]
async fn sets_made_at_once_leave_one_whole_set() {
    let (staff, database) = team().await;
    let session = session_in(&staff, &started(&database, OLU, true, 0).await).await;
    let by = actor();
    // Holding the codes table stops the first make after it has begun, so the second starts while it is open.
    let holder = connect(&database).await.expect("connects");
    let hold = "BEGIN; LOCK TABLE identity.staff_recovery_codes IN EXCLUSIVE MODE";
    holder.batch_execute(hold).await.expect("holds");
    let (first, second, ()) = tokio::join!(
        staff.make_codes(&session, &by),
        async {
            waiting_on_locks(&database, 1).await;
            staff.make_codes(&session, &by).await
        },
        async {
            waiting_on_locks(&database, 2).await;
            holder.batch_execute("COMMIT").await.expect("lets go");
        }
    );
    let (first, second) = (first.unwrap().unwrap(), second.unwrap().unwrap());
    let kept = stored(&database, OLU).await;
    assert_eq!(kept.len(), 10);
    let whole = |made: &crate::MadeCodes| {
        made.codes
            .iter()
            .all(|code| kept.contains(&hex(&code.hash())))
    };
    assert!(
        whole(&first) != whole(&second),
        "exactly one set is kept whole"
    );
    let kept_set = if whole(&first) {
        &first.set
    } else {
        &second.set
    };
    assert_eq!(
        staff.save_codes(&session, kept_set, &actor()).await,
        Ok(true)
    );
}
