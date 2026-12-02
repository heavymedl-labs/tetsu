//! Making a staff member a business's owner, in Postgres as the application role (ADR-0100): only one who has joined
//! and holds no role there becomes owner, no staff member is ever made, and every try is recorded for Tetsu. Every
//! path is taken in this one build, so its copy of the store covers them all.

use serde_json::json;
use tetsu_kernel::Address;
use tetsu_postgres::connect;
use tetsu_postgres::test_support::{TestDatabase, migrated_database};

use crate::adapters::postgres::PostgresStaff;
use crate::codes_tests::waiting_on_locks;
use crate::join_tests::{actor, app_pool, as_db_admin, number, recorded, replace};
use crate::{Accounts, BusinessId, Identity, Owning};

const FERN: BusinessId = BusinessId::new(3);
const OAK: BusinessId = BusinessId::new(4);

async fn ready() -> TestDatabase {
    migrated_database(&[&Identity])
        .await
        .expect("a migrated test database")
}

/// A staff member made by the database administrator, with a passkey when `joined`; their id.
async fn staff(database: &TestDatabase, email: &str, joined: bool) -> i64 {
    as_db_admin(
        database,
        &format!("INSERT INTO identity.staff (name, email) VALUES ('Ada Park', '{email}')"),
    )
    .await;
    let id = number(
        database,
        &format!("SELECT id FROM identity.staff WHERE email = '{email}'"),
    )
    .await;
    if joined {
        as_db_admin(
            database,
            &format!(
                "INSERT INTO identity.staff_passkeys (credential_id, staff_id, passkey, created_at)
                   VALUES (sha256('{id}'::bytea), {id}, '{{}}', now())"
            ),
        )
        .await;
    }
    id
}

/// Makes the staff member an email names the owner of a business, as seeding does, and says what came of it.
async fn make_owner(database: &TestDatabase, business: BusinessId, email: &str) -> String {
    let staff = Accounts::new(PostgresStaff::new(app_pool(database)));
    let owning = staff
        .make_owner(
            business,
            &Address::parse(email).expect("an address"),
            &actor(),
        )
        .await;
    match owning {
        Ok(Owning::Made(staff)) => format!("made {}", staff.get()),
        Ok(Owning::Held(staff)) => format!("held {}", staff.get()),
        Ok(Owning::Owned) => "owned".to_string(),
        Ok(Owning::Disabled) => "disabled".to_string(),
        Ok(Owning::Unjoined) => "unjoined".to_string(),
        Err(error) => error.to_string(),
    }
}

/// Every role, as business, staff member, and role.
async fn roles(database: &TestDatabase) -> Vec<String> {
    connect(database)
        .await
        .expect("connects")
        .query(
            "SELECT concat_ws('|', tenant_id, staff_id, role_name)
             FROM identity.staff_roles ORDER BY tenant_id, staff_id",
            &[],
        )
        .await
        .expect("reads")
        .iter()
        .map(|row| row.try_get(0).expect("text"))
        .collect()
}

/// Each try's business and staff member, oldest first, from Tetsu's record.
async fn whom(database: &TestDatabase) -> Vec<String> {
    connect(database)
        .await
        .expect("connects")
        .query(
            "SELECT concat_ws('|', payload->>'business_id', coalesce(payload->>'staff_id', '-'), payload->>'actor')
             FROM identity.outbox_global WHERE event_type = 'identity.staff_owner_made' ORDER BY id",
            &[],
        )
        .await
        .expect("reads")
        .iter()
        .map(|row| row.try_get(0).expect("text"))
        .collect()
}

/// A staff member who has joined becomes the owner of the business named, and only that one, whatever the case of
/// the email; a second try leaves the role as it is, and the business's own record learns nothing.
#[tokio::test]
async fn a_joined_staff_member_is_made_owner_once() {
    let database = ready().await;
    let ada = staff(&database, "ada@example.com", true).await;
    assert_eq!(
        make_owner(&database, FERN, "ADA@example.com").await,
        format!("made {ada}")
    );
    assert_eq!(
        make_owner(&database, FERN, "ada@example.com").await,
        format!("held {ada}")
    );
    assert_eq!(roles(&database).await, [format!("3|{ada}|owner")]);
    assert_eq!(
        recorded(&database, "identity.staff_owner_made").await,
        [json!(["changed", null]), json!(["unchanged", null])]
    );
    assert_eq!(
        whom(&database).await,
        [
            format!("3|{ada}|admin-1@browser"),
            format!("3|{ada}|admin-1@browser")
        ]
    );
    assert_eq!(
        number(&database, "SELECT count(*) FROM identity.outbox").await,
        0
    );
}

/// Owning one business gives nothing at another, and each is made separately.
#[tokio::test]
async fn owning_one_business_owns_no_other() {
    let database = ready().await;
    let ada = staff(&database, "ada@example.com", true).await;
    make_owner(&database, FERN, "ada@example.com").await;
    assert_eq!(roles(&database).await, [format!("3|{ada}|owner")]);
    assert_eq!(
        make_owner(&database, OAK, "ada@example.com").await,
        format!("made {ada}")
    );
    assert_eq!(
        roles(&database).await,
        [format!("3|{ada}|owner"), format!("4|{ada}|owner")]
    );
}

/// A role held already, even one below owner, is left as it is: seeding never changes nor removes a role.
#[tokio::test]
async fn a_role_held_already_is_left_as_it_is() {
    let database = ready().await;
    let ada = staff(&database, "ada@example.com", true).await;
    as_db_admin(
        &database,
        &format!(
            "INSERT INTO identity.staff_roles (tenant_id, staff_id, role_name) VALUES (3, {ada}, 'instructor')"
        ),
    )
    .await;
    assert_eq!(
        make_owner(&database, FERN, "ada@example.com").await,
        format!("held {ada}")
    );
    assert_eq!(roles(&database).await, [format!("3|{ada}|instructor")]);
}

/// Someone who has not joined, invited or unknown, is made nothing, and no staff member is made for them; a disabled
/// staff member is made nothing even once joined. Each try is recorded as refused, with why.
#[tokio::test]
async fn no_one_unjoined_or_disabled_is_made_owner() {
    let database = ready().await;
    let bo = staff(&database, "bo@example.com", false).await;
    let ada = staff(&database, "ada@example.com", true).await;
    as_db_admin(
        &database,
        &format!("UPDATE identity.staff SET disabled_at = now() WHERE id = {ada}"),
    )
    .await;
    assert_eq!(
        make_owner(&database, FERN, "bo@example.com").await,
        "unjoined"
    );
    assert_eq!(
        make_owner(&database, FERN, "cy@example.com").await,
        "unjoined"
    );
    assert_eq!(
        make_owner(&database, FERN, "ada@example.com").await,
        "disabled"
    );
    assert_eq!(roles(&database).await, Vec::<String>::new());
    assert_eq!(
        number(&database, "SELECT count(*) FROM identity.staff").await,
        2
    );
    assert_eq!(
        recorded(&database, "identity.staff_owner_made").await,
        [
            json!(["refused", "unjoined"]),
            json!(["refused", "unjoined"]),
            json!(["refused", "disabled"])
        ]
    );
    assert_eq!(
        whom(&database).await,
        [
            format!("3|{bo}|admin-1@browser"),
            "3|-|admin-1@browser".to_string(),
            format!("3|{ada}|admin-1@browser")
        ]
    );
}

/// Storage that answers what it never should, a null, an unknown outcome, or an outcome with no staff member, makes
/// no one owner.
#[tokio::test]
async fn answers_storage_never_gives_make_no_owner() {
    let mut said = Vec::new();
    for body in [
        "SELECT NULL::text, NULL::bigint",
        "SELECT 'maybe', 1::bigint",
        "SELECT 'owner', NULL::bigint",
        "SELECT 'held', NULL::bigint",
    ] {
        let database = ready().await;
        replace(
            &database,
            "staff_make_owner(text)",
            "TABLE (outcome text, owner bigint)",
            body,
        )
        .await;
        said.push(make_owner(&database, FERN, "ada@example.com").await);
        assert_eq!(roles(&database).await, Vec::<String>::new());
    }
    assert!(said[0].starts_with("storage failed: "), "{said:?}");
    assert_eq!(
        said[1..],
        [
            "storage failed: making an owner answered \"maybe\"",
            "storage failed: making an owner answered \"owner\"",
            "storage failed: making an owner answered \"held\"",
        ]
    );
}

/// Storage that cannot be read, answers nothing, or refuses makes no one owner and records nothing.
#[tokio::test]
async fn failing_storage_makes_no_owner() {
    let database = ready().await;
    let mut said = Vec::new();
    for (returns, body) in [
        (
            "TABLE (outcome bigint, owner bigint)",
            "SELECT 1::bigint, 1::bigint",
        ),
        (
            "TABLE (outcome text, owner bigint)",
            "SELECT 'owner', 1::bigint WHERE false",
        ),
        ("TABLE (outcome text, owner text)", "SELECT 'owner', 'ada'"),
    ] {
        replace(&database, "staff_make_owner(text)", returns, body).await;
        said.push(make_owner(&database, FERN, "ada@example.com").await);
    }
    as_db_admin(
        &database,
        "REVOKE EXECUTE ON FUNCTION identity.staff_make_owner(text) FROM tetsu_identity",
    )
    .await;
    said.push(make_owner(&database, FERN, "ada@example.com").await);
    assert!(said[0].starts_with("storage failed: "), "{said:?}");
    assert!(said[1].starts_with("storage failed: "), "{said:?}");
    assert!(said[2].starts_with("storage failed: "), "{said:?}");
    assert_eq!(
        said[3],
        "storage failed: permission denied for function staff_make_owner"
    );
    assert_eq!(roles(&database).await, Vec::<String>::new());
    assert_eq!(
        number(&database, "SELECT count(*) FROM identity.outbox_global").await,
        0
    );
}

/// A disable that commits while a grant waits on the staff member's row wins: the grant reads it, and makes them
/// nothing.
#[tokio::test]
async fn a_disable_made_meanwhile_wins() {
    let database = ready().await;
    staff(&database, "ada@example.com", true).await;
    let holder = connect(&database).await.expect("connects");
    let hold = "BEGIN; UPDATE identity.staff SET disabled_at = now()";
    holder.batch_execute(hold).await.expect("holds");
    let (made, ()) = tokio::join!(make_owner(&database, FERN, "ada@example.com"), async {
        waiting_on_locks(&database, 1).await;
        holder.batch_execute("COMMIT").await.expect("commits");
    });
    assert_eq!(made, "disabled");
    assert_eq!(roles(&database).await, Vec::<String>::new());
}

/// A business that has an owner gains none, so a removal its owner made stands: someone removed is not made owner
/// again, and is recorded as refused.
#[tokio::test]
async fn a_business_with_an_owner_gains_none() {
    let database = ready().await;
    let ada = staff(&database, "ada@example.com", true).await;
    let bo = staff(&database, "bo@example.com", true).await;
    as_db_admin(
        &database,
        &format!("INSERT INTO identity.staff_roles (tenant_id, staff_id, role_name) VALUES (3, {bo}, 'owner')"),
    )
    .await;
    assert_eq!(
        make_owner(&database, FERN, "ada@example.com").await,
        "owned"
    );
    assert_eq!(roles(&database).await, [format!("3|{bo}|owner")]);
    assert_eq!(
        recorded(&database, "identity.staff_owner_made").await,
        [json!(["refused", "owned"])]
    );
    assert_eq!(whom(&database).await, [format!("3|{ada}|admin-1@browser")]);
    assert_eq!(
        make_owner(&database, OAK, "ada@example.com").await,
        format!("made {ada}")
    );
}

/// Two grants at once at a business with no owner, for two people, wait for each other on the business's own lock,
/// so it gains one owner, never two.
#[tokio::test]
async fn grants_at_once_give_one_owner() {
    let database = ready().await;
    let ada = staff(&database, "ada@example.com", true).await;
    let bo = staff(&database, "bo@example.com", true).await;
    let holder = connect(&database).await.expect("connects");
    let hold =
        "BEGIN; SELECT pg_advisory_xact_lock(hashtextextended('identity.staff_make_owner:3', 0))";
    holder.batch_execute(hold).await.expect("holds");
    let (first, second, ()) = tokio::join!(
        make_owner(&database, FERN, "ada@example.com"),
        make_owner(&database, FERN, "bo@example.com"),
        async {
            waiting_on_locks(&database, 2).await;
            holder.batch_execute("COMMIT").await.expect("lets go");
        }
    );
    let mut said = [first, second];
    said.sort();
    let owner = if said[0] == format!("made {ada}") {
        ada
    } else {
        bo
    };
    assert_eq!(said, [format!("made {owner}"), "owned".to_string()]);
    assert_eq!(roles(&database).await, [format!("3|{owner}|owner")]);
}
