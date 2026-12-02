//! Identity's Postgres adapter. Driver types stay in this file (ADR-0007).

use std::fmt::Write;
use std::marker::PhantomData;
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tetsu_kernel::{Address, Migration, Requester};
use tetsu_postgres::{Failure, ModuleTransaction, NewEvent, Pool, TenantTransaction};
use tokio_postgres::Row;
use tokio_postgres::types::{FromSql, ToSql};

use crate::domain::{
    Acceptance, Account, AccountId, Actor, Addition, AddressAsked, AddressConfirmed,
    AddressRemoved, AdminSummary, BusinessId, CeremonyKind, CodeSet, Disabling, Ending, Error,
    FailedCheck, HeldPasskey, Invitation, InviteId, Invitee, Issue, ListedSession, Login, Member,
    Membership, NewPasskey, NewStaffInvite, NotificationAddress, OpenInvite, Owning, PersonName,
    RateLimit, Realm, Redemption, Refusal, Removal, Role, RoleChange, Session, SessionId,
    SessionStart, Signer, StaffIssue, TakenAddition, TakenCeremony, Team, TeamChange, TeamInvite,
    TeamMember, TimeLeft,
};
use crate::ports::{
    AddressStore, AdminDirectory, AdminStore, CodeStore, LoginStore, StaffDirectory, StaffStore,
    TeamStore,
};
use crate::use_cases::Accounts;

/// The login flow every realm shares, written once as the admin realm's (ADR-0091).
const LOGIN_FLOW: &str = include_str!("../../migrations/0014_login.sql");

/// Each name of the admin realm's that staff's copy of the login flow swaps for its own (ADR-0091). Every table
/// and function is swapped schema-qualified, so a word that only resembles one, such as `'login'`, is left alone.
/// The same list renders migration 15 and staff's statements, and migration 15 is pinned once applied, so a swap
/// added for a statement that also changes the migration fails the pin: such a statement needs a swap of its own.
const STAFF: &[(&str, &str)] = &[
    ("identity.admin_sessions", "identity.staff_sessions"),
    ("identity.admins", "identity.staff"),
    ("identity.passkeys", "identity.staff_passkeys"),
    ("identity.ceremonies", "identity.staff_ceremonies"),
    ("identity.invites", "identity.staff_invites"),
    ("admin_id", "staff_id"),
    ("wanted_admin", "wanted_staff"),
    ("'admin'", "'staff'"),
    ("identity.start_session", "identity.staff_start_session"),
    ("identity.use_session", "identity.staff_use_session"),
    ("identity.session_left", "identity.staff_session_left"),
    (
        "identity.describe_session",
        "identity.staff_describe_session",
    ),
    ("identity.log_out", "identity.staff_log_out"),
    ("identity.holding", "identity.staff_holding"),
    ("identity.joining", "identity.staff_joining"),
    ("identity.begin_join", "identity.staff_begin_join"),
    ("identity.join_by_link", "identity.staff_join_by_link"),
    ("identity.begin_login", "identity.staff_begin_login"),
    ("identity.take_ceremony", "identity.staff_take_ceremony"),
    ("identity.signer", "identity.staff_signer"),
    ("identity.login", "identity.staff_login"),
    ("identity.account", "identity.staff_account"),
    ("identity.sessions_of", "identity.staff_sessions_of"),
    (
        "identity.end_other_sessions",
        "identity.staff_end_other_sessions",
    ),
    ("identity.adder", "identity.staff_adder"),
    ("identity.begin_addition", "identity.staff_begin_addition"),
    ("identity.take_addition", "identity.staff_take_addition"),
    ("identity.add_passkey", "identity.staff_add_passkey"),
    (
        "identity.end_every_session",
        "identity.staff_end_every_session",
    ),
];

/// Staff's copy of the login flow, rendered once from the admin realm's.
static STAFF_LOGIN: LazyLock<String> = LazyLock::new(|| tetsu_postgres::render(LOGIN_FLOW, STAFF));

pub static MIGRATIONS: LazyLock<Vec<Migration>> = LazyLock::new(|| {
    vec![
        Migration {
            version: 1,
            sql: include_str!("../../migrations/0001_admins.sql"),
        },
        // Identity records what the admin command does, for the audit record (ADR-0043, ADR-0045).
        Migration {
            version: 2,
            sql: tetsu_postgres::OUTBOX,
        },
        Migration {
            version: 4,
            sql: include_str!("../../migrations/0004_rate_limits.sql"),
        },
        Migration {
            version: 5,
            sql: include_str!("../../migrations/0005_admin_email.sql"),
        },
        Migration {
            version: 6,
            sql: tetsu_postgres::INBOX,
        },
        Migration {
            version: 7,
            sql: include_str!("../../migrations/0007_set_admin_email.sql"),
        },
        Migration {
            version: 9,
            sql: tetsu_postgres::INBOX_DELIVERY,
        },
        Migration {
            version: 10,
            sql: include_str!("../../migrations/0010_refusal_limit.sql"),
        },
        Migration {
            version: 11,
            sql: include_str!("../../migrations/0011_validate_refusal_limit.sql"),
        },
        Migration {
            version: 13,
            sql: include_str!("../../migrations/0013_staff.sql"),
        },
        Migration {
            version: 14,
            sql: LOGIN_FLOW,
        },
        Migration {
            version: 15,
            sql: STAFF_LOGIN.as_str(),
        },
        Migration {
            version: 16,
            sql: include_str!("../../migrations/0016_staff_join.sql"),
        },
        Migration {
            version: 17,
            sql: include_str!("../../migrations/0017_staff_invite.sql"),
        },
        Migration {
            version: 18,
            sql: include_str!("../../migrations/0018_staff_notice.sql"),
        },
        Migration {
            version: 19,
            sql: include_str!("../../migrations/0019_staff_team.sql"),
        },
        Migration {
            version: 20,
            sql: include_str!("../../migrations/0020_validate_invite_limit.sql"),
        },
        Migration {
            version: 21,
            sql: include_str!("../../migrations/0021_staff_recovery_codes.sql"),
        },
        Migration {
            version: 22,
            sql: include_str!("../../migrations/0022_staff_last_seen.sql"),
        },
        Migration {
            version: 23,
            sql: include_str!("../../migrations/0023_staff_notification_address.sql"),
        },
        Migration {
            version: 24,
            sql: include_str!("../../migrations/0024_staff_owner.sql"),
        },
    ]
});
/// Identity's schema, which names the role its transactions act as (ADR-0042).
const SCHEMA: &str = "identity";

const INSERT_ADMIN: &str = include_str!("../../sql/insert_admin.sql");
const ADMIN_EMAIL: &str = include_str!("../../sql/admin_email.sql");
const SET_ADMIN_EMAIL: &str = include_str!("../../sql/set_admin_email.sql");
const USE_SESSION: &str = include_str!("../../sql/use_session.sql");
const SESSION_LEFT: &str = include_str!("../../sql/session_left.sql");
const LOG_OUT: &str = include_str!("../../sql/log_out.sql");
const ISSUE_INVITE: &str = include_str!("../../sql/issue_invite.sql");
const STAFF_ISSUE_INVITE: &str = include_str!("../../sql/staff_issue_invite.sql");
const STAFF_MAKE_OWNER: &str = include_str!("../../sql/staff_make_owner.sql");
const STAFF_INVITATION: &str = include_str!("../../sql/staff_invitation.sql");
const STAFF_ACCEPT_INVITE: &str = include_str!("../../sql/staff_accept_invite.sql");
const STAFF_BUSINESS: &str = include_str!("../../sql/staff_business.sql");
const STAFF_ROLE: &str = include_str!("../../sql/staff_role.sql");
const STAFF_BUSINESSES: &str = include_str!("../../sql/staff_businesses.sql");
const STAFF_ADDRESS: &str = include_str!("../../sql/staff_address.sql");
const STAFF_ASK_ADDRESS: &str = include_str!("../../sql/staff_ask_address.sql");
const STAFF_CONFIRM_ADDRESS: &str = include_str!("../../sql/staff_confirm_address.sql");
const STAFF_REMOVE_ADDRESS: &str = include_str!("../../sql/staff_remove_address.sql");
const STAFF_WITHDRAW_CODE: &str = include_str!("../../sql/staff_withdraw_code.sql");
const STAFF_TEAM: &str = include_str!("../../sql/staff_team.sql");
const STAFF_OPEN_INVITES: &str = include_str!("../../sql/staff_open_invites.sql");
const STAFF_INVITE_FROM: &str = include_str!("../../sql/staff_invite_from.sql");
const STAFF_CHANGE_ROLE: &str = include_str!("../../sql/staff_change_role.sql");
const STAFF_REMOVE: &str = include_str!("../../sql/staff_remove.sql");
const STAFF_CANCEL_INVITE: &str = include_str!("../../sql/staff_cancel_invite.sql");
const STAFF_CODES: &str = include_str!("../../sql/staff_codes.sql");
const STAFF_MAKE_CODES: &str = include_str!("../../sql/staff_make_codes.sql");
const STAFF_SAVE_CODES: &str = include_str!("../../sql/staff_save_codes.sql");
const DISABLE_ADMIN: &str = include_str!("../../sql/disable_admin.sql");
const END_ADMIN_SESSIONS: &str = include_str!("../../sql/end_admin_sessions.sql");
const END_REALM_SESSIONS: &str = include_str!("../../sql/end_realm_sessions.sql");
const LIST_ADMINS: &str = include_str!("../../sql/list_admins.sql");
const ENABLE_ADMIN: &str = include_str!("../../sql/enable_admin.sql");
const INVITEE: &str = include_str!("../../sql/invitee.sql");
const REMOVE_PASSKEYS: &str = include_str!("../../sql/remove_passkeys.sql");
const BEGIN_LOGIN: &str = include_str!("../../sql/begin_login.sql");
const ADMIT: &str = include_str!("../../sql/admit.sql");
const FAIL: &str = include_str!("../../sql/fail.sql");
const TAKE_LOGIN: &str = include_str!("../../sql/take_login.sql");
const SIGNER: &str = include_str!("../../sql/signer.sql");
const LOGIN: &str = include_str!("../../sql/login.sql");
const ACCOUNT: &str = include_str!("../../sql/account.sql");
const ADDER: &str = include_str!("../../sql/adder.sql");
const BEGIN_ADDITION: &str = include_str!("../../sql/begin_addition.sql");
const TAKE_ADDITION: &str = include_str!("../../sql/take_addition.sql");
const ADD_PASSKEY: &str = include_str!("../../sql/add_passkey.sql");
const RECORD: &str = include_str!("../../sql/record.sql");
const BEGIN_JOIN: &str = include_str!("../../sql/begin_join.sql");
const TAKE_CEREMONY: &str = include_str!("../../sql/take_ceremony.sql");
const REDEEM_INVITE: &str = include_str!("../../sql/redeem_invite.sql");
const SESSIONS_OF: &str = include_str!("../../sql/sessions_of.sql");
const END_OTHER_SESSIONS: &str = include_str!("../../sql/end_other_sessions.sql");
/// The kind of ceremony join keeps.
const JOIN: &str = "join";

/// An event for the audit record: its type, and a payload of IDs and facts, never names or tokens (ADR-0045).
type Recorded = Option<(&'static str, String)>;
/// What a statement's rows came to, if anything, and the event that records it.
type Decided<T> = Result<(Option<T>, Recorded), Error>;
/// What makes a statement's event of the rows it returned.
type MakesEvent<'a> = &'a (dyn Fn(&[Row]) -> Result<Recorded, Error> + Sync);

/// Identity's admin realm over Postgres, for the composition root. It returns the use cases, never the store
/// itself (ADR-0021).
///
/// The use cases are there:
///
/// ```no_run
/// # async fn reach(pool: tetsu_postgres::Pool) {
/// let _ = tetsu_identity::postgres_store(pool).session(["x"]).await;
/// # }
/// ```
///
/// The handle is not a store of any port, whatever their methods are called:
///
/// ```compile_fail,E0277
/// # fn bypass(pool: tetsu_postgres::Pool) {
/// fn store(_: &impl tetsu_identity::AdminStore) {}
/// store(&tetsu_identity::postgres_store(pool));
/// # }
/// ```
///
/// ```compile_fail,E0277
/// # fn bypass(pool: tetsu_postgres::Pool) {
/// fn store(_: &impl tetsu_identity::LoginStore) {}
/// store(&tetsu_identity::postgres_store(pool));
/// # }
/// ```
///
/// ```compile_fail,E0277
/// # fn bypass(pool: tetsu_postgres::Pool) {
/// fn store(_: &impl tetsu_identity::AdminDirectory) {}
/// store(&tetsu_identity::postgres_store(pool));
/// # }
/// ```
///
/// It derefs to nothing, so no store's methods are reached through it:
///
/// ```compile_fail,E0277
/// # fn bypass(pool: tetsu_postgres::Pool) {
/// fn derefs(_: &impl std::ops::Deref) {}
/// derefs(&tetsu_identity::postgres_store(pool));
/// # }
/// ```
///
/// And the store inside it is private:
///
/// ```compile_fail,E0616
/// # fn bypass(pool: tetsu_postgres::Pool) {
/// let _ = &tetsu_identity::postgres_store(pool).store;
/// # }
/// ```
#[must_use]
pub fn postgres_store(pool: Pool) -> Accounts<impl AdminStore> {
    Accounts::new(PostgresAdmins::new(pool))
}

/// Identity's staff realm over Postgres, for the composition root: the use cases of staff's login flow, never the
/// store itself (ADR-0021), as [`postgres_store`] gives admins'.
///
/// ```compile_fail,E0277
/// # fn bypass(pool: tetsu_postgres::Pool) {
/// fn store(_: &impl tetsu_identity::LoginStore) {}
/// store(&tetsu_identity::postgres_staff_store(pool));
/// # }
/// ```
#[must_use]
pub fn postgres_staff_store(pool: Pool) -> Accounts<impl StaffStore> {
    Accounts::new(PostgresStaff::new(pool))
}

/// A realm's store over Postgres: one login flow for every realm, each running its own realm's statements
/// (ADR-0091).
pub(crate) struct PostgresLogin<R> {
    pool: Pool,
    realm: PhantomData<R>,
}

/// The admin realm's store, which also keeps the admin directory.
pub(crate) type PostgresAdmins = PostgresLogin<Admins>;

/// The staff realm's store.
pub(crate) type PostgresStaff = PostgresLogin<Staff>;

impl<R> PostgresLogin<R> {
    pub(crate) const fn new(pool: Pool) -> Self {
        Self {
            pool,
            realm: PhantomData,
        }
    }
}

/// What a realm's store runs differently from another's: which realm it is, and its statements.
pub(crate) trait PostgresRealm: Send + Sync + 'static {
    const REALM: Realm;
    fn queries() -> &'static Queries;
}

/// The admin realm, whose statements are written as they run.
pub(crate) enum Admins {}

/// The staff realm, whose statements are rendered from the admins' (ADR-0091).
pub(crate) enum Staff {}

impl PostgresRealm for Admins {
    const REALM: Realm = Realm::Admin;

    fn queries() -> &'static Queries {
        &ADMIN_QUERIES
    }
}

impl PostgresRealm for Staff {
    const REALM: Realm = Realm::Staff;

    fn queries() -> &'static Queries {
        &STAFF_QUERIES
    }
}

/// The statements a realm's login flow runs, each calling only that realm's functions.
pub(crate) struct Queries {
    use_session: &'static str,
    session_left: &'static str,
    log_out: &'static str,
    invitee: &'static str,
    begin_join: &'static str,
    take_ceremony: &'static str,
    redeem: &'static str,
    /// The business an invite link names, for a realm whose invites each business keeps, so redeeming one runs in
    /// that business's transaction; none for a realm whose invites are global.
    business: Option<&'static str>,
    begin_login: &'static str,
    take_login: &'static str,
    signer: &'static str,
    login: &'static str,
    account: &'static str,
    adder: &'static str,
    sessions_of: &'static str,
    end_other_sessions: &'static str,
    begin_addition: &'static str,
    take_addition: &'static str,
    add_passkey: &'static str,
}

const ADMIN_QUERIES: Queries = Queries {
    use_session: USE_SESSION,
    session_left: SESSION_LEFT,
    log_out: LOG_OUT,
    invitee: INVITEE,
    begin_join: BEGIN_JOIN,
    take_ceremony: TAKE_CEREMONY,
    redeem: REDEEM_INVITE,
    business: None,
    begin_login: BEGIN_LOGIN,
    take_login: TAKE_LOGIN,
    signer: SIGNER,
    login: LOGIN,
    account: ACCOUNT,
    adder: ADDER,
    sessions_of: SESSIONS_OF,
    end_other_sessions: END_OTHER_SESSIONS,
    begin_addition: BEGIN_ADDITION,
    take_addition: TAKE_ADDITION,
    add_passkey: ADD_PASSKEY,
};

/// Staff's statements: the admins' rendered by the same swaps as staff's functions, but for finding and redeeming
/// an invite, which each business keeps (ADR-0089). Rendered once, and kept for the life of the process.
static STAFF_QUERIES: LazyLock<Queries> = LazyLock::new(|| {
    let staff = |query: &str| -> &'static str { tetsu_postgres::render(query, STAFF).leak() };
    Queries {
        use_session: staff(USE_SESSION),
        session_left: staff(SESSION_LEFT),
        log_out: staff(LOG_OUT),
        invitee: include_str!("../../sql/staff_invitee.sql"),
        begin_join: staff(BEGIN_JOIN),
        take_ceremony: staff(TAKE_CEREMONY),
        redeem: include_str!("../../sql/staff_join.sql"),
        business: Some(include_str!("../../sql/staff_business.sql")),
        begin_login: staff(BEGIN_LOGIN),
        take_login: staff(TAKE_LOGIN),
        signer: staff(SIGNER),
        login: staff(LOGIN),
        account: staff(ACCOUNT),
        adder: staff(ADDER),
        sessions_of: staff(SESSIONS_OF),
        end_other_sessions: staff(END_OTHER_SESSIONS),
        begin_addition: staff(BEGIN_ADDITION),
        take_addition: staff(TAKE_ADDITION),
        add_passkey: staff(ADD_PASSKEY),
    }
});

/// Every statement runs alone in a transaction as Identity's role, which reaches sessions only through its lookup
/// functions (ADR-0042).
impl<R: Sync> PostgresLogin<R> {
    async fn query(
        &self,
        statement: &str,
        parameters: &[&(dyn ToSql + Sync)],
    ) -> Result<Vec<Row>, Error> {
        self.query_recording(statement, parameters, &|_| Ok(None))
            .await
    }

    /// Runs a lookup function that answers yes, no, or nothing in its `done` column, and records the event `event`
    /// makes of the answer, whatever it is, in the same transaction.
    async fn change(
        &self,
        statement: &str,
        parameters: &[&(dyn ToSql + Sync)],
        event: impl Fn(Option<bool>) -> (&'static str, String) + Sync,
    ) -> Result<Option<bool>, Error> {
        self.decided(Place::Module, statement, parameters, |rows| {
            let answer = answered(rows, "done")?;
            Ok((answer, Some(event(answer))))
        })
        .await
    }

    /// Runs a lookup function that ends sessions and counts them, or answers nothing for an unknown admin, and
    /// records the event `event` makes of the count.
    async fn ended(
        &self,
        statement: &str,
        parameters: &[&(dyn ToSql + Sync)],
        event: impl Fn(Option<u64>) -> (&'static str, String) + Sync,
    ) -> Result<Option<u64>, Error> {
        self.decided(Place::Module, statement, parameters, |rows| {
            let count = counted(rows, "ended")?;
            Ok((count, Some(event(count))))
        })
        .await
    }

    /// Runs a statement whose answer `read` makes of the rows it returned, with the event it records, in the same
    /// transaction, and returns the answer: none for an account or passkey that does not exist. It runs where
    /// `place` says.
    async fn decided<T: Copy + Send + Sync>(
        &self,
        place: Place,
        statement: &str,
        parameters: &[&(dyn ToSql + Sync)],
        read: impl Fn(&[Row]) -> Decided<T> + Sync,
    ) -> Result<Option<T>, Error> {
        let answer = OnceLock::new();
        self.query_recording_in(place, statement, parameters, &|rows| {
            let (decided, recorded) = read(rows)?;
            let _ = answer.set(decided);
            Ok(recorded)
        })
        .await?;
        Ok(answer.get().copied().flatten())
    }

    /// Runs a statement, and records the event `event` makes of what it returned, if any, in the same transaction,
    /// so a change is never left unrecorded, nor an event recorded for a change that rolled back. One build of this
    /// serves every caller, so every path through it is tested once.
    async fn query_recording(
        &self,
        statement: &str,
        parameters: &[&(dyn ToSql + Sync)],
        event: MakesEvent<'_>,
    ) -> Result<Vec<Row>, Error> {
        self.query_recording_in(Place::Module, statement, parameters, event)
            .await
    }

    /// [`Self::query_recording`], where `place` says.
    async fn query_recording_in(
        &self,
        place: Place,
        statement: &str,
        parameters: &[&(dyn ToSql + Sync)],
        event: MakesEvent<'_>,
    ) -> Result<Vec<Row>, Error> {
        on_pool(&self.pool, place, statement, parameters, event).await
    }
}

/// Where a statement runs, and whose record its event goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// As the module, recorded for Tetsu.
    Module,
    /// In a business's own transaction, recorded for it.
    Business(i64),
    /// In a business's own transaction, recorded for Tetsu, as an operator's change is, whose event may name what a
    /// business must not see, such as whether a person was staff already.
    ForTetsu(i64),
}

impl Place {
    /// In `business`'s own transaction and record when one is named, and as the module otherwise.
    fn of(business: Option<i64>) -> Self {
        business.map_or(Self::Module, Self::Business)
    }
}

/// A transaction begun where a [`Place`] says, which records its event where that place says too.
enum Scope<'a> {
    Module(ModuleTransaction<'a>),
    Business(TenantTransaction<'a>),
    ForTetsu(TenantTransaction<'a>),
}

impl<'a> Scope<'a> {
    async fn begin(
        client: &'a mut tetsu_postgres::Object,
        place: Place,
    ) -> Result<Self, tokio_postgres::Error> {
        match place {
            Place::Module => ModuleTransaction::begin(client, SCHEMA)
                .await
                .map(Self::Module),
            Place::Business(tenant) => TenantTransaction::begin(client, SCHEMA, tenant)
                .await
                .map(Self::Business),
            Place::ForTetsu(tenant) => TenantTransaction::begin(client, SCHEMA, tenant)
                .await
                .map(Self::ForTetsu),
        }
    }

    async fn record(&self, event: &NewEvent<'_>) -> Result<String, tokio_postgres::Error> {
        match self {
            Self::Module(transaction) => transaction.record(event).await,
            Self::Business(transaction) => transaction.record(event).await,
            Self::ForTetsu(transaction) => transaction.record_global(event).await,
        }
    }

    async fn commit(self) -> Result<(), tokio_postgres::Error> {
        match self {
            Self::Module(transaction) => transaction.commit().await,
            Self::Business(transaction) | Self::ForTetsu(transaction) => transaction.commit().await,
        }
    }
}

impl<'a> std::ops::Deref for Scope<'a> {
    type Target = tetsu_postgres::Transaction<'a>;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Module(transaction) => transaction,
            Self::Business(transaction) | Self::ForTetsu(transaction) => transaction,
        }
    }
}

async fn run(
    client: &mut tetsu_postgres::Object,
    place: Place,
    statement: &str,
    parameters: &[&(dyn ToSql + Sync)],
    event: MakesEvent<'_>,
) -> Result<Vec<Row>, Error> {
    let transaction = Scope::begin(client, place).await.map_err(|e| sorted(&e))?;
    let prepared = transaction
        .prepare_cached(statement)
        .await
        .map_err(|e| sorted(&e))?;
    let rows = transaction
        .query(&prepared, parameters)
        .await
        .map_err(|e| sorted(&e))?;
    if let Some((kind, payload)) = event(&rows)? {
        let event = NewEvent {
            kind,
            version: 1,
            payload: &payload,
            keep: false,
        };
        transaction.record(&event).await.map_err(|e| sorted(&e))?;
    }
    transaction.commit().await.map_err(|e| commit_failed(&e))?;
    Ok(rows)
}

/// Runs a statement on a connection from `pool`, as [`run`] does, and clears the pool's cached statements when the
/// database says they are stale, so the next request prepares them afresh.
async fn on_pool(
    pool: &Pool,
    place: Place,
    statement: &str,
    parameters: &[&(dyn ToSql + Sync)],
    event: MakesEvent<'_>,
) -> Result<Vec<Row>, Error> {
    let mut client = pool.get().await.map_err(pool_failed)?;
    let result = run(&mut client, place, statement, parameters, event).await;
    if let Err(Error::Unavailable(why)) = &result {
        tetsu_postgres::clear_if_stale(pool, why);
    }
    result
}

/// The business an invite link names, by `query`, for a realm whose invites each business keeps, read in a short
/// transaction of its own (ADR-0042); none for a realm whose invites are global, or a link no open invite has. What
/// it finds is checked again where the invite is used up, so a business it reads wrongly joins no one.
async fn business_of(
    pool: &Pool,
    query: Option<&str>,
    link: &[u8; 32],
) -> Result<Option<i64>, Error> {
    let Some(query) = query else {
        return Ok(None);
    };
    on_pool(pool, Place::Module, query, &[&link.as_slice()], &|_| {
        Ok(None)
    })
    .await
    .and_then(|rows| rows.first().map(|row| column(row, "tenant_id")).transpose())
}

/// The stored kind of a realm's limit: staff's logins and joins have rooms of their own, so one realm's traffic
/// never spends another's, while recording refusals is bounded for a network across realms (ADR-0081).
fn limit_kind(realm: Realm, limit: RateLimit) -> String {
    match (realm, limit) {
        (Realm::Staff, RateLimit::LoginBegin | RateLimit::LoginFailure | RateLimit::Join) => {
            format!("staff_{}", limit.as_str())
        }
        _ => limit.as_str().to_string(),
    }
}

/// How a statement failed. Identity's own functions raise three codes of their own, and each is a fault of the code
/// that called them, so storage: TD001, a session started for an admin not enabled, which only a login that
/// holds an enabled admin's row ever starts; TD002, an isolation level other than read committed; and TD003, a
/// login that would change more of a passkey than its counter and backup flags.
fn sorted(error: &tokio_postgres::Error) -> Error {
    failed(tetsu_postgres::sort(error))
}

fn commit_failed(error: &tokio_postgres::Error) -> Error {
    failed(tetsu_postgres::sort_commit(error))
}

fn pool_failed(error: deadpool_postgres::PoolError) -> Error {
    failed(tetsu_postgres::sort_pool(error))
}

/// Identity holds no row a caller may take by its value, so a taken row is a storage failure like any other.
fn failed(failure: Failure) -> Error {
    match failure {
        Failure::Temporary(why) => Error::Unavailable(why),
        Failure::Taken { message, .. } | Failure::Permanent(message) => Error::Storage(message),
    }
}

fn column<'a, T: FromSql<'a>>(row: &'a Row, name: &str) -> Result<T, Error> {
    row.try_get(name).map_err(|e| sorted(&e))
}

impl<R: PostgresRealm> LoginStore for PostgresLogin<R> {
    const REALM: Realm = R::REALM;

    async fn use_session(&self, hash: &[u8; 32]) -> Result<Option<Session>, Error> {
        let rows = self
            .query(
                R::queries().use_session,
                &[&hash.as_slice(), &Self::REALM.as_str()],
            )
            .await?;
        rows.first()
            .map(|row| session_from(row, hash, Self::REALM))
            .transpose()
    }

    async fn session_left(&self, hash: &[u8; 32]) -> Result<Option<TimeLeft>, Error> {
        let rows = self
            .query(
                R::queries().session_left,
                &[&hash.as_slice(), &Self::REALM.as_str()],
            )
            .await?;
        rows.first()
            .map(|row| {
                Ok(TimeLeft {
                    idle: column(row, "idle_left")?,
                    absolute: column(row, "absolute_left")?,
                })
            })
            .transpose()
    }

    async fn delete_session(&self, hash: &[u8; 32], actor: &Actor) -> Result<bool, Error> {
        let parameters: [&(dyn ToSql + Sync); 2] = [&hash.as_slice(), &Self::REALM.as_str()];
        let ended = self
            .decided(Place::Module, R::queries().log_out, &parameters, |rows| {
                logged_out(rows, Self::REALM, actor)
            })
            .await?;
        Ok(ended.unwrap_or(false))
    }

    async fn invitee(&self, link: &[u8; 32]) -> Result<Option<Invitee>, Error> {
        self.query(R::queries().invitee, &[&link.as_slice()])
            .await?
            .first()
            .map(invitee_from)
            .transpose()
    }

    async fn begin_join(
        &self,
        token: &[u8; 32],
        admin: AccountId,
        link: &[u8; 32],
        state: &str,
    ) -> Result<bool, Error> {
        let parameters: [&(dyn ToSql + Sync); 4] =
            [&token.as_slice(), &admin.get(), &link.as_slice(), &state];
        begun(&self.query(R::queries().begin_join, &parameters).await?)
    }

    async fn take_join(&self, token: &[u8; 32]) -> Result<Option<TakenCeremony>, Error> {
        self.query(R::queries().take_ceremony, &[&token.as_slice(), &JOIN])
            .await?
            .first()
            .map(ceremony_from)
            .transpose()
    }

    async fn redeem_invite(
        &self,
        ceremony: &TakenCeremony,
        passkey: &NewPasskey,
        session: &SessionStart,
        actor: &Actor,
    ) -> Result<Option<Redemption>, Error> {
        let id = ceremony.admin.get();
        let transports = passkey.transports.join(" ");
        let replacing = session.replacing.as_ref().map(<[u8; 32]>::as_slice);
        let device = actor.device().map(|device| device.to_string());
        let parameters: [&(dyn ToSql + Sync); 8] = [
            &ceremony.link_hash.as_slice(),
            &id,
            &passkey.credential_id,
            &passkey.passkey,
            &transports,
            &session.hash.as_slice(),
            &replacing,
            &device,
        ];
        let business = business_of(&self.pool, R::queries().business, &ceremony.link_hash).await?;
        self.decided(
            Place::of(business),
            R::queries().redeem,
            &parameters,
            |rows| redemption(rows, R::REALM, id, &passkey.credential_id, actor),
        )
        .await
    }

    async fn admit(&self, limit: RateLimit, from: &Requester) -> Result<Option<Duration>, Error> {
        let rows = self
            .query(
                ADMIT,
                &[&limit_kind(R::REALM, limit), &from.as_bytes().as_slice()],
            )
            .await?;
        wait_in(&rows)
    }

    async fn record_refusal(
        &self,
        from: &Requester,
        route: &'static str,
        check: FailedCheck,
        actor: &Actor,
    ) -> Result<(), Error> {
        let network = from.as_bytes().as_slice();
        let payload = json!({"route": route, "reason": check.as_str()});
        // Recorded while the network has room; past that, the first refusal of each window says that the ones
        // after it go unrecorded, so a stretch with no records is never silent.
        for (limit, kind) in [
            (RateLimit::Refusal, "identity.request_refused"),
            (RateLimit::RefusalFlood, "identity.refusals_suppressed"),
        ] {
            let admitted = self
                .decided(Place::Module, ADMIT, &[&limit.as_str(), &network], |rows| {
                    admitted_to_record(rows, kind, actor, &payload)
                })
                .await?;
            if admitted == Some(true) {
                break;
            }
        }
        Ok(())
    }

    async fn fail(&self, from: &Requester) -> Result<(), Error> {
        let failure = limit_kind(R::REALM, RateLimit::LoginFailure);
        self.query(FAIL, &[&failure, &from.as_bytes().as_slice()])
            .await
            .map(drop)
    }

    async fn begin_login(&self, token: &[u8; 32], state: &str) -> Result<(), Error> {
        self.query(R::queries().begin_login, &[&token.as_slice(), &state])
            .await
            .map(drop)
    }

    async fn refuse(&self, refusal: &Refusal<'_>, actor: &Actor) -> Result<(), Error> {
        let payload = naming(
            Self::REALM,
            refusal.admin.map(AccountId::get),
            json!({"credential": refusal.credential.map(hex)}),
        );
        self.query_recording(RECORD, &[], &|_| {
            Ok(Some(reasoned(
                event_kind(refusal.kind),
                actor,
                Some(refusal.reason),
                payload.clone(),
            )))
        })
        .await
        .map(drop)
    }

    async fn take_login(&self, token: &[u8; 32]) -> Result<Option<String>, Error> {
        taken_state(
            &self
                .query(R::queries().take_login, &[&token.as_slice()])
                .await?,
        )
    }

    async fn signer(&self, credential: &[u8]) -> Result<Option<Signer>, Error> {
        self.query(R::queries().signer, &[&credential])
            .await?
            .first()
            .map(|row| signer_from(row, credential))
            .transpose()
    }

    async fn login(
        &self,
        signer: &Signer,
        passkey: &str,
        session: &SessionStart,
        actor: &Actor,
    ) -> Result<Option<Login>, Error> {
        let id = signer.admin.get();
        let credential = signer.credential.as_slice();
        let replacing = session.replacing.as_ref().map(<[u8; 32]>::as_slice);
        let device = actor.device().map(|device| device.to_string());
        let parameters: [&(dyn ToSql + Sync); 7] = [
            &credential,
            &id,
            &signer.passkey,
            &passkey,
            &session.hash.as_slice(),
            &replacing,
            &device,
        ];
        self.decided(Place::Module, R::queries().login, &parameters, |rows| {
            logging_in(rows, R::REALM, signer, passkey, actor)
        })
        .await
    }

    async fn account(&self, session: &[u8; 32]) -> Result<Option<Account>, Error> {
        account_from(
            &self
                .query(R::queries().account, &[&session.as_slice()])
                .await?,
        )
    }

    async fn adder(&self, session: &[u8; 32]) -> Result<Option<Account>, Error> {
        account_from(
            &self
                .query(R::queries().adder, &[&session.as_slice()])
                .await?,
        )
    }

    async fn sessions_of(&self, session: &[u8; 32]) -> Result<Vec<ListedSession>, Error> {
        self.query(R::queries().sessions_of, &[&session.as_slice()])
            .await?
            .iter()
            .map(listed)
            .collect()
    }

    async fn end_other_sessions(
        &self,
        session: &[u8; 32],
        only: Option<&SessionId>,
        actor: &Actor,
    ) -> Result<Ending, Error> {
        let only = only.map(SessionId::as_str);
        let parameters: [&(dyn ToSql + Sync); 2] = [&session.as_slice(), &only];
        let ending = self
            .decided(
                Place::Module,
                R::queries().end_other_sessions,
                &parameters,
                |rows| ending(rows, R::REALM, only, actor),
            )
            .await?;
        Ok(ending.unwrap_or(Ending::NoSession))
    }

    async fn begin_addition(
        &self,
        token: &[u8; 32],
        session: &[u8; 32],
        admin: AccountId,
        state: &str,
    ) -> Result<bool, Error> {
        let parameters: [&(dyn ToSql + Sync); 4] =
            [&token.as_slice(), &session.as_slice(), &admin.get(), &state];
        begun(&self.query(R::queries().begin_addition, &parameters).await?)
    }

    async fn take_addition(
        &self,
        token: &[u8; 32],
        session: &[u8; 32],
    ) -> Result<Option<TakenAddition>, Error> {
        self.query(
            R::queries().take_addition,
            &[&token.as_slice(), &session.as_slice()],
        )
        .await?
        .first()
        .map(|row| taken_addition(row, token, session))
        .transpose()
    }

    async fn add_passkey(
        &self,
        addition: &TakenAddition,
        passkey: &NewPasskey,
        actor: &Actor,
    ) -> Result<Option<Addition>, Error> {
        let transports = passkey.transports.join(" ");
        let parameters: [&(dyn ToSql + Sync); 6] = [
            &addition.token.as_slice(),
            &addition.session.as_slice(),
            &addition.admin.get(),
            &passkey.credential_id,
            &passkey.passkey,
            &transports,
        ];
        self.decided(
            Place::Module,
            R::queries().add_passkey,
            &parameters,
            |rows| adding(rows, R::REALM, addition.admin.get(), passkey, actor),
        )
        .await
    }
}

impl AdminDirectory for PostgresAdmins {
    async fn insert_admin(
        &self,
        name: &PersonName,
        email: Option<&Address>,
        actor: &Actor,
    ) -> Result<AccountId, Error> {
        let parameters: [&(dyn ToSql + Sync); 2] = [&name.as_str(), &email.map(Address::as_str)];
        created(
            self.decided(Place::Module, INSERT_ADMIN, &parameters, |rows| {
                creation(rows, actor)
            })
            .await?,
        )
    }

    async fn admin_email(&self, admin: AccountId) -> Result<Option<Address>, Error> {
        self.query(ADMIN_EMAIL, &[&admin.get()])
            .await?
            .first()
            .map_or(Ok(None), |row| column::<Option<String>>(row, "email"))
            .and_then(|email| email.as_deref().map(address_from).transpose())
    }

    async fn set_admin_email(
        &self,
        admin: AccountId,
        email: &Address,
        actor: &Actor,
    ) -> Result<Option<bool>, Error> {
        let id = admin.get();
        // The event names the admin, never the address, as creating one does.
        self.change(SET_ADMIN_EMAIL, &[&id, &email.as_str()], |changed| {
            event(
                "identity.admin_email_set",
                actor,
                outcome(changed),
                json!({"admin_id": id}),
            )
        })
        .await
    }

    async fn issue_invite(
        &self,
        hash: &[u8; 32],
        admin: AccountId,
        actor: &Actor,
    ) -> Result<Option<Issue>, Error> {
        let id = admin.get();
        let parameters: [&(dyn ToSql + Sync); 2] = [&hash.as_slice(), &id];
        self.decided(Place::Module, ISSUE_INVITE, &parameters, |rows| {
            issuance(rows, id, actor)
        })
        .await
    }

    async fn remove_passkeys(
        &self,
        admin: AccountId,
        actor: &Actor,
    ) -> Result<Option<Removal>, Error> {
        let id = admin.get();
        self.decided(Place::Module, REMOVE_PASSKEYS, &[&id], |rows| {
            removing(rows, id, actor)
        })
        .await
    }

    async fn disable_admin(
        &self,
        admin: AccountId,
        actor: &Actor,
    ) -> Result<Option<Disabling>, Error> {
        let id = admin.get();
        self.decided(Place::Module, DISABLE_ADMIN, &[&id], |rows| {
            let found = rows.first().map(disabling_from).transpose()?.flatten();
            let payload = found.map_or_else(
                || json!({"admin_id": id}),
                |done| {
                    json!({
                        "admin_id": id,
                        "sessions_ended": done.sessions_ended,
                        "links_ended": done.links_ended,
                    })
                },
            );
            let outcome = outcome(found.map(|done| done.done));
            Ok((
                found,
                Some(event("identity.admin_disabled", actor, outcome, payload)),
            ))
        })
        .await
    }

    async fn enable_admin(&self, admin: AccountId, actor: &Actor) -> Result<Option<bool>, Error> {
        let id = admin.get();
        self.change(ENABLE_ADMIN, &[&id], |enabled| {
            let payload = json!({"admin_id": id});
            event("identity.admin_enabled", actor, outcome(enabled), payload)
        })
        .await
    }

    async fn end_admin_sessions(
        &self,
        admin: AccountId,
        realm: Realm,
        actor: &Actor,
    ) -> Result<Option<u64>, Error> {
        let (id, name) = (admin.get(), realm.as_str());
        let parameters: [&(dyn ToSql + Sync); 2] = [&id, &name];
        self.ended(END_ADMIN_SESSIONS, &parameters, |ended| {
            let payload = json!({"admin_id": id, "realm": name, "ended": ended});
            event(
                "identity.sessions_ended",
                actor,
                outcome(ended.map(|ended| ended > 0)),
                payload,
            )
        })
        .await
    }

    async fn end_realm_sessions(&self, realm: Realm, actor: &Actor) -> Result<u64, Error> {
        let name = realm.as_str();
        let ended = self
            .ended(END_REALM_SESSIONS, &[&name], |ended| {
                let payload = json!({"realm": name, "ended": ended});
                event(
                    "identity.sessions_ended",
                    actor,
                    outcome(ended.map(|ended| ended > 0)),
                    payload,
                )
            })
            .await?;
        ended.ok_or_else(answered_nothing)
    }

    async fn list_admins(&self) -> Result<Vec<AdminSummary>, Error> {
        self.query(LIST_ADMINS, &[])
            .await?
            .iter()
            .map(summary_from)
            .collect()
    }
}

impl StaffDirectory for PostgresStaff {
    async fn issue_staff_invite(
        &self,
        invite: &NewStaffInvite,
        hash: &[u8; 32],
        actor: &Actor,
    ) -> Result<StaffIssue, Error> {
        let NewStaffInvite {
            business,
            name,
            email,
            role,
        } = invite;
        let parameters: [&(dyn ToSql + Sync); 4] = [
            &hash.as_slice(),
            &name.as_str(),
            &email.as_str(),
            &role.as_str(),
        ];
        // The operator invites for Tetsu, and the event says whether the person was staff already, or disabled, which
        // may be from another business, so it goes to Tetsu's record, not the business's.
        self.decided(
            Place::ForTetsu(business.get()),
            STAFF_ISSUE_INVITE,
            &parameters,
            |rows| staff_issuance(rows, *business, *role, actor),
        )
        .await?
        .ok_or_else(answered_nothing)
    }

    async fn make_owner(
        &self,
        business: BusinessId,
        email: &Address,
        actor: &Actor,
    ) -> Result<Owning, Error> {
        // As an invite's, the event says whether the person has joined, or is disabled, which may be from another
        // business, so it goes to Tetsu's record.
        self.decided(
            Place::ForTetsu(business.get()),
            STAFF_MAKE_OWNER,
            &[&email.as_str()],
            |rows| owning(rows, business, actor),
        )
        .await?
        .ok_or_else(answered_nothing)
    }

    async fn invitation(&self, link: &[u8; 32]) -> Result<Option<Invitation>, Error> {
        self.query(STAFF_INVITATION, &[&link.as_slice()])
            .await?
            .first()
            .map(invitation_from)
            .transpose()
    }

    async fn accept_invite(
        &self,
        link: &[u8; 32],
        session: &[u8; 32],
        staff: AccountId,
        actor: &Actor,
    ) -> Result<Acceptance, Error> {
        // A link with no open invite names no business, so it is refused, and recorded, as the module (ADR-0089).
        let business = business_of(&self.pool, Some(STAFF_BUSINESS), link).await?;
        let id = staff.get();
        let parameters: [&(dyn ToSql + Sync); 2] = [&link.as_slice(), &session.as_slice()];
        self.decided(
            Place::of(business),
            STAFF_ACCEPT_INVITE,
            &parameters,
            |rows| acceptance(rows, id, actor),
        )
        .await?
        .ok_or_else(answered_nothing)
    }
}

impl TeamStore for PostgresStaff {
    async fn role_at(&self, business: BusinessId, staff: AccountId) -> Result<Option<Role>, Error> {
        let rows = self
            .query_recording_in(
                Place::Business(business.get()),
                STAFF_ROLE,
                &[&staff.get()],
                &|_| Ok(None),
            )
            .await?;
        rows.first()
            .map(|row| role_in(row, "role_name"))
            .transpose()
    }

    async fn businesses(&self, staff: AccountId) -> Result<Vec<Membership>, Error> {
        let rows = self.query(STAFF_BUSINESSES, &[&staff.get()]).await?;
        rows.iter().map(membership_from).collect()
    }

    async fn team(&self, business: BusinessId) -> Result<Team, Error> {
        let place = Place::Business(business.get());
        let none: MakesEvent<'_> = &|_| Ok(None);
        let members = self
            .query_recording_in(place, STAFF_TEAM, &[], none)
            .await?;
        let invites = self
            .query_recording_in(place, STAFF_OPEN_INVITES, &[], none)
            .await?;
        team_from(&members, &invites)
    }

    async fn invite_from(
        &self,
        member: &Member,
        invite: &TeamInvite,
        hash: &[u8; 32],
        actor: &Actor,
    ) -> Result<(TeamChange, bool), Error> {
        let reachable: Vec<&str> = Role::ALL
            .into_iter()
            .filter(|role| member.role.reaches(*role))
            .map(Role::as_str)
            .collect();
        let parameters: [&(dyn ToSql + Sync); 7] = [
            &member.staff.get(),
            &member.role.as_str(),
            &reachable,
            &hash.as_slice(),
            &invite.name.as_ref().map(PersonName::as_str),
            &invite.email.as_str(),
            &invite.role.as_str(),
        ];
        let role = invite.role;
        self.decided(
            Place::Business(member.business.get()),
            STAFF_INVITE_FROM,
            &parameters,
            |rows| sent_from_team(rows, role, actor),
        )
        .await?
        .ok_or_else(answered_nothing)
    }

    async fn change_role(
        &self,
        member: &Member,
        change: RoleChange,
        actor: &Actor,
    ) -> Result<TeamChange, Error> {
        let RoleChange {
            staff,
            held,
            wanted,
        } = change;
        let id = staff.get();
        let parameters: [&(dyn ToSql + Sync); 5] = [
            &member.staff.get(),
            &member.role.as_str(),
            &id,
            &held.as_str(),
            &wanted.as_str(),
        ];
        let recording = Recording {
            statement: STAFF_CHANGE_ROLE,
            parameters: &parameters,
            kind: "identity.staff_role_changed",
            done: "changed",
            payload: json!({"staff_id": id, "from": held.as_str(), "to": wanted.as_str()}),
        };
        self.team_change(member, recording, actor).await
    }

    async fn remove_staff(
        &self,
        member: &Member,
        staff: AccountId,
        held: Role,
        actor: &Actor,
    ) -> Result<TeamChange, Error> {
        let id = staff.get();
        let parameters: [&(dyn ToSql + Sync); 4] = [
            &member.staff.get(),
            &member.role.as_str(),
            &id,
            &held.as_str(),
        ];
        let recording = Recording {
            statement: STAFF_REMOVE,
            parameters: &parameters,
            kind: "identity.staff_removed",
            done: "removed",
            payload: json!({"staff_id": id, "role": held.as_str()}),
        };
        self.team_change(member, recording, actor).await
    }

    async fn cancel_invite(
        &self,
        member: &Member,
        invite: &InviteId,
        held: Role,
        actor: &Actor,
    ) -> Result<TeamChange, Error> {
        let parameters: [&(dyn ToSql + Sync); 4] = [
            &member.staff.get(),
            &member.role.as_str(),
            &invite.as_str(),
            &held.as_str(),
        ];
        let recording = Recording {
            statement: STAFF_CANCEL_INVITE,
            parameters: &parameters,
            kind: "identity.staff_invite_cancelled",
            done: "cancelled",
            payload: json!({"invite_id": invite.as_str(), "role": held.as_str()}),
        };
        self.team_change(member, recording, actor).await
    }

    async fn admit_inviter(&self, staff: AccountId) -> Result<Option<Duration>, Error> {
        // A limit's key is 16 bytes, as a network's is; a staff member's id fills the last eight, under a kind no
        // network's limit shares.
        let mut key = [0; 16];
        key[8..].copy_from_slice(&staff.get().to_be_bytes());
        let rows = self
            .query(ADMIT, &[&"staff_invite", &key.as_slice()])
            .await?;
        wait_in(&rows)
    }
}

impl AddressStore for PostgresStaff {
    async fn address(&self, session: &Session) -> Result<NotificationAddress, Error> {
        let staff = session.admin().get();
        let rows = self
            .query(STAFF_ADDRESS, &[&session.hash.as_slice(), &staff])
            .await?;
        rows.first()
            .map_or(Ok(NotificationAddress::default()), notification_from)
    }

    async fn ask_address(
        &self,
        session: &Session,
        email: &Address,
        hash: &[u8; 32],
        actor: &Actor,
    ) -> Result<AddressAsked, Error> {
        let staff = session.admin().get();
        let parameters: [&(dyn ToSql + Sync); 4] = [
            &session.hash.as_slice(),
            &staff,
            &email.as_str(),
            &hash.as_slice(),
        ];
        let asked = self
            .decided(Place::Module, STAFF_ASK_ADDRESS, &parameters, |rows| {
                let asked = asked_from(rows)?;
                let reason = match asked {
                    AddressAsked::Sent => None,
                    AddressAsked::Stale => Some("stale"),
                    AddressAsked::Same => Some("same"),
                    AddressAsked::Limited(_) => Some("limited"),
                };
                let payload = naming(Realm::Staff, staff, json!({}));
                Ok((
                    Some(asked),
                    Some(reasoned(
                        "identity.address_code_sent",
                        actor,
                        reason,
                        payload,
                    )),
                ))
            })
            .await?;
        asked.ok_or_else(answered_nothing)
    }

    async fn confirm_address(
        &self,
        session: &Session,
        hash: &[u8; 32],
        actor: &Actor,
    ) -> Result<AddressConfirmed, Error> {
        let staff = session.admin().get();
        let parameters: [&(dyn ToSql + Sync); 3] =
            [&session.hash.as_slice(), &staff, &hash.as_slice()];
        let confirmed = self
            .decided(Place::Module, STAFF_CONFIRM_ADDRESS, &parameters, |rows| {
                let confirmed = confirmed_from(rows)?;
                let (reason, replaced) = match confirmed {
                    AddressConfirmed::Confirmed { replaced } => (None, replaced),
                    AddressConfirmed::Wrong => (Some("wrong"), false),
                    AddressConfirmed::Spent => (Some("spent"), false),
                };
                let payload = naming(Realm::Staff, staff, json!({ "replaced": replaced }));
                Ok((
                    Some(confirmed),
                    Some(reasoned(
                        "identity.address_confirmed",
                        actor,
                        reason,
                        payload,
                    )),
                ))
            })
            .await?;
        confirmed.ok_or_else(answered_nothing)
    }

    async fn remove_address(
        &self,
        session: &Session,
        actor: &Actor,
    ) -> Result<AddressRemoved, Error> {
        let staff = session.admin().get();
        let parameters: [&(dyn ToSql + Sync); 2] = [&session.hash.as_slice(), &staff];
        let removed = self
            .decided(Place::Module, STAFF_REMOVE_ADDRESS, &parameters, |rows| {
                let removed = removed_from(rows)?;
                let reason = match removed {
                    AddressRemoved::Removed => None,
                    AddressRemoved::Stale => Some("stale"),
                    AddressRemoved::Absent => Some("absent"),
                };
                let payload = naming(Realm::Staff, staff, json!({}));
                Ok((
                    Some(removed),
                    Some(reasoned("identity.address_removed", actor, reason, payload)),
                ))
            })
            .await?;
        removed.ok_or_else(answered_nothing)
    }

    async fn withdraw_code(
        &self,
        session: &Session,
        hash: &[u8; 32],
        actor: &Actor,
    ) -> Result<(), Error> {
        let staff = session.admin().get();
        let parameters: [&(dyn ToSql + Sync); 3] =
            [&session.hash.as_slice(), &staff, &hash.as_slice()];
        self.decided(Place::Module, STAFF_WITHDRAW_CODE, &parameters, |rows| {
            let withdrawn = answered(rows, "withdrawn")?.unwrap_or(false);
            let outcome = if withdrawn { "changed" } else { "unchanged" };
            let payload = naming(Realm::Staff, staff, json!({}));
            Ok((
                Some(()),
                Some(event(
                    "identity.address_code_withdrawn",
                    actor,
                    outcome,
                    payload,
                )),
            ))
        })
        .await
        .map(drop)
    }
}

/// What removing an address came to, as storage answers it; an answer it never gives is a storage failure.
fn removed_from(rows: &[Row]) -> Result<AddressRemoved, Error> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "removed")?;
    match outcome.as_str() {
        "removed" => Ok(AddressRemoved::Removed),
        "stale" => Ok(AddressRemoved::Stale),
        "none" => Ok(AddressRemoved::Absent),
        _ => Err(Error::Storage(format!(
            "removing an address answered {outcome:?}"
        ))),
    }
}

/// A staff member's address, as storage answers it.
fn notification_from(row: &Row) -> Result<NotificationAddress, Error> {
    Ok(NotificationAddress {
        email: column(row, "email")?,
        pending: column(row, "pending")?,
    })
}

/// What asking for a code came to, as storage answers it; an answer it never gives is a storage failure.
fn asked_from(rows: &[Row]) -> Result<AddressAsked, Error> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "outcome")?;
    match outcome.as_str() {
        "sent" => Ok(AddressAsked::Sent),
        "stale" => Ok(AddressAsked::Stale),
        "same" => Ok(AddressAsked::Same),
        "limited" => wait_in(rows).map(|wait| AddressAsked::Limited(wait.unwrap_or_default())),
        _ => Err(Error::Storage(format!(
            "asking for a code answered {outcome:?}"
        ))),
    }
}

/// What typing a code came to, as storage answers it; an answer it never gives is a storage failure.
fn confirmed_from(rows: &[Row]) -> Result<AddressConfirmed, Error> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "outcome")?;
    match outcome.as_str() {
        "confirmed" => Ok(AddressConfirmed::Confirmed {
            replaced: column(row, "replaced")?,
        }),
        "wrong" => Ok(AddressConfirmed::Wrong),
        "spent" => Ok(AddressConfirmed::Spent),
        _ => Err(Error::Storage(format!(
            "typing a code answered {outcome:?}"
        ))),
    }
}

impl CodeStore for PostgresStaff {
    async fn codes(&self, staff: AccountId) -> Result<Option<CodeSet>, Error> {
        let rows = self.query(STAFF_CODES, &[&staff.get()]).await?;
        rows.first().map(code_set_from).transpose()
    }

    async fn make_codes(
        &self,
        session: &Session,
        hashes: &[[u8; 32]],
        actor: &Actor,
    ) -> Result<Option<(SessionId, bool)>, Error> {
        let hashes: Vec<&[u8]> = hashes.iter().map(<[u8; 32]>::as_slice).collect();
        let staff = session.admin().get();
        let parameters: [&(dyn ToSql + Sync); 3] = [&session.hash.as_slice(), &staff, &hashes];
        let made = OnceLock::new();
        self.query_recording(STAFF_MAKE_CODES, &parameters, &|rows| {
            let found = rows.first().map(made_from).transpose()?;
            let reason = found.is_none().then_some("stale");
            let replaced = found.as_ref().is_some_and(|(_, replaced)| *replaced);
            let _ = made.set(found);
            let payload = naming(Realm::Staff, staff, json!({ "replaced": replaced }));
            Ok(Some(reasoned(
                "identity.recovery_codes_made",
                actor,
                reason,
                payload,
            )))
        })
        .await?;
        Ok(made.into_inner().flatten())
    }

    async fn save_codes(
        &self,
        session: &Session,
        set: &SessionId,
        actor: &Actor,
    ) -> Result<bool, Error> {
        let staff = session.admin().get();
        let parameters: [&(dyn ToSql + Sync); 3] =
            [&session.hash.as_slice(), &staff, &set.as_str()];
        let saved = self
            .decided(Place::Module, STAFF_SAVE_CODES, &parameters, |rows| {
                let saved = answered(rows, "saved")?.unwrap_or(false);
                let outcome = if saved { "changed" } else { "unchanged" };
                let payload = naming(Realm::Staff, staff, json!({ "set": set.as_str() }));
                Ok((
                    Some(saved),
                    Some(event(
                        "identity.recovery_codes_saved",
                        actor,
                        outcome,
                        payload,
                    )),
                ))
            })
            .await?;
        Ok(saved.unwrap_or(false))
    }
}

/// A staff member's set of codes as storage answers it; a count below zero is a storage failure.
fn code_set_from(row: &Row) -> Result<CodeSet, Error> {
    Ok(CodeSet {
        made_at: column(row, "made_at")?,
        saved: column::<Option<std::time::SystemTime>>(row, "saved_at")?.is_some(),
        unused: count(row, "unused")?,
    })
}

/// A new set's public id, and whether it replaced a saved set.
fn made_from(row: &Row) -> Result<(SessionId, bool), Error> {
    Ok((SessionId(column(row, "set_id")?), column(row, "replaced")?))
}

/// A Team page change: its statement and parameters, and how it is recorded: its event's kind, the outcome storage
/// answers once it is made, and the event's payload, to which the outcome is added.
struct Recording<'a> {
    statement: &'a str,
    parameters: &'a [&'a (dyn ToSql + Sync)],
    kind: &'static str,
    done: &'static str,
    payload: Value,
}

impl PostgresStaff {
    /// Runs one of the Team page's changes in the member's business, reading its outcome, and records it there as
    /// the recording says: changed when storage answered its `done`, unchanged for a role held already, and refused
    /// otherwise, with the reason.
    async fn team_change(
        &self,
        member: &Member,
        recording: Recording<'_>,
        actor: &Actor,
    ) -> Result<TeamChange, Error> {
        let Recording {
            statement,
            parameters,
            kind,
            done,
            payload,
        } = recording;
        self.decided(
            Place::Business(member.business.get()),
            statement,
            parameters,
            |rows| team_changed(rows, kind, done, payload.clone(), actor),
        )
        .await?
        .ok_or_else(answered_nothing)
    }
}

/// How long an attempt must wait under a limit, as admitting it answers, or none for one admitted.
fn wait_in(rows: &[Row]) -> Result<Option<Duration>, Error> {
    rows.first()
        .map(|row| column::<Option<i64>>(row, "wait"))
        .transpose()
        .map(|wait| {
            wait.flatten()
                .map(|seconds| Duration::from_secs(seconds.unsigned_abs()))
        })
}

/// A business's team, from its staff's rows and its open invites'.
fn team_from(members: &[Row], invites: &[Row]) -> Result<Team, Error> {
    Ok(Team {
        members: members.iter().map(member_from).collect::<Result<_, _>>()?,
        invites: invites
            .iter()
            .map(open_invite_from)
            .collect::<Result<_, _>>()?,
    })
}

/// A business a staff member works for, as storage answers it.
fn membership_from(row: &Row) -> Result<Membership, Error> {
    Ok(Membership {
        business: BusinessId::new(column(row, "tenant_id")?),
        role: role_in(row, "role_name")?,
    })
}

/// A role in a row's column; one Identity never writes is a storage failure.
fn role_in(row: &Row, name: &str) -> Result<Role, Error> {
    let role: String = column(row, name)?;
    Role::parse(&role).ok_or_else(|| Error::Storage(format!("a staff role is {role:?}")))
}

fn member_from(row: &Row) -> Result<TeamMember, Error> {
    Ok(TeamMember {
        staff: AccountId::new(column(row, "staff_id")?),
        name: column(row, "name")?,
        email: column(row, "email")?,
        role: role_in(row, "role_name")?,
        joined_at: column(row, "joined_at")?,
        last_seen: column(row, "last_seen_at")?,
    })
}

fn open_invite_from(row: &Row) -> Result<OpenInvite, Error> {
    Ok(OpenInvite {
        id: InviteId(SessionId(column(row, "invite_id")?)),
        staff: AccountId::new(column(row, "staff_id")?),
        email: column(row, "email")?,
        role: role_in(row, "role_name")?,
        ends_at: column(row, "ends_at")?,
    })
}

/// Reads what one of the Team page's changes came to, and makes the event it records in the business's own record.
/// An outcome Identity's database never writes is a storage failure.
fn team_changed(
    rows: &[Row],
    kind: &'static str,
    done: &str,
    payload: Value,
    actor: &Actor,
) -> Decided<TeamChange> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "outcome")?;
    let (change, said) = match outcome.as_str() {
        _ if outcome == done => (TeamChange::Done, "changed"),
        "unchanged" => (TeamChange::Unchanged, "unchanged"),
        "stale" => (TeamChange::Stale, "refused"),
        "last_owner" => (TeamChange::LastOwner, "refused"),
        _ => {
            return Err(Error::Storage(format!(
                "a change to a team answered {outcome:?}"
            )));
        }
    };
    let mut payload = payload;
    payload["reason"] = json!((said == "refused").then_some(outcome.as_str()));
    Ok((Some(change), Some(event(kind, actor, said, payload))))
}

/// What each answer to an invite from the Team page comes to, and the reason its record gives.
const SENT: [(&str, TeamChange, Option<&str>); 5] = [
    ("issued", TeamChange::Done, None),
    ("disabled", TeamChange::Done, Some("not_issued")),
    ("member", TeamChange::Member, Some("member")),
    ("stale", TeamChange::Stale, Some("stale")),
    ("beyond", TeamChange::Refused, Some("beyond")),
];

/// Reads what an invite from the Team page came to, and makes the event it records in the business's own record:
/// changed, naming the staff member, when one was issued, and refused otherwise, with the reason. A disabled staff
/// member is recorded as not issued, naming no one, and answers as sent, so the business learns nothing another
/// gave them (ADR-0096).
fn sent_from_team(rows: &[Row], role: Role, actor: &Actor) -> Decided<(TeamChange, bool)> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "outcome")?;
    let Some((_, change, reason)) = SENT.iter().find(|(said, _, _)| *said == outcome) else {
        return Err(Error::Storage(format!(
            "inviting from a team answered {outcome:?}"
        )));
    };
    let (change, reason) = (*change, *reason);
    let issued = outcome == "issued";
    let named = issued || outcome == "member";
    let staff = if named {
        Some(column::<i64>(row, "invited")?)
    } else {
        None
    };
    let payload = json!({"staff_id": staff, "role": role.as_str()});
    Ok((
        Some((change, issued)),
        Some(reasoned("identity.staff_invited", actor, reason, payload)),
    ))
}

/// An open invite's business, role, and whether its person has joined; a role Identity never writes is a storage
/// failure.
fn invitation_from(row: &Row) -> Result<Invitation, Error> {
    let role: String = column(row, "role_name")?;
    Ok(Invitation {
        business: BusinessId::new(column(row, "tenant_id")?),
        role: Role::parse(&role)
            .ok_or_else(|| Error::Storage(format!("an invite gives the role {role:?}")))?,
        joined: column(row, "joined")?,
    })
}

/// Reads what accepting an invite came to, and makes the event it records in the business's own record: changed
/// when the role was added, unchanged for a member already, and refused otherwise, with the reason. It names the
/// staff member, never the link.
fn acceptance(rows: &[Row], staff: i64, actor: &Actor) -> Decided<Acceptance> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "outcome")?;
    let accepted = Acceptance::parse(&outcome)
        .ok_or_else(|| Error::Storage(format!("accepting an invite answered {outcome:?}")))?;
    let (said, reason) = match accepted {
        Acceptance::Accepted => ("changed", None),
        Acceptance::Member => ("unchanged", None),
        _ => ("refused", Some(outcome.as_str())),
    };
    let payload = json!({"staff_id": staff, "reason": reason});
    Ok((
        Some(accepted),
        Some(event("identity.invite_accepted", actor, said, payload)),
    ))
}

/// Reads what issuing a staff invite came to, and makes the event it records in Tetsu's record: changed when an
/// invite was issued, and refused otherwise, with the reason. It names the business, the staff member, the role, and
/// whether the staff member was made by it, never a name, an address, or the link.
fn staff_issuance(
    rows: &[Row],
    business: BusinessId,
    role: Role,
    actor: &Actor,
) -> Decided<StaffIssue> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "outcome")?;
    let staff: i64 = column(row, "invited")?;
    let created: bool = column(row, "created")?;
    let issue = match outcome.as_str() {
        "issued" => StaffIssue::Issued {
            staff: AccountId::new(staff),
            created,
            renamed: column(row, "renamed")?,
        },
        "disabled" => StaffIssue::Disabled,
        "member" => StaffIssue::Member,
        _ => {
            return Err(Error::Storage(format!(
                "issuing a staff invite answered {outcome:?}"
            )));
        }
    };
    let reason = (outcome != "issued").then_some(outcome.as_str());
    let payload = json!({
        "business_id": business.get(),
        "staff_id": staff,
        "role": role.as_str(),
        "created": created,
    });
    Ok((
        Some(issue),
        Some(reasoned("identity.staff_invited", actor, reason, payload)),
    ))
}

/// What making an owner came to, with its event: changed for an owner made, unchanged for a role held already, and
/// refused for a business with an owner already, or someone disabled or not joined, which the payload names.
fn owning(rows: &[Row], business: BusinessId, actor: &Actor) -> Decided<Owning> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let outcome: String = column(row, "outcome")?;
    let owner: Option<i64> = column(row, "owner")?;
    let (owning, done) = match (outcome.as_str(), owner) {
        ("owner", Some(staff)) => (Owning::Made(AccountId::new(staff)), "changed"),
        ("held", Some(staff)) => (Owning::Held(AccountId::new(staff)), "unchanged"),
        ("owned", _) => (Owning::Owned, "refused"),
        ("disabled", _) => (Owning::Disabled, "refused"),
        ("unjoined", _) => (Owning::Unjoined, "refused"),
        _ => {
            return Err(Error::Storage(format!(
                "making an owner answered {outcome:?}"
            )));
        }
    };
    let reason = (done == "refused").then_some(outcome.as_str());
    let payload = json!({
        "business_id": business.get(),
        "staff_id": owner,
        "role": "owner",
        "reason": reason,
    });
    Ok((
        Some(owning),
        Some(event("identity.staff_owner_made", actor, done, payload)),
    ))
}

/// An audit event: its type, and a payload of IDs, counts, and facts, never names or tokens, with who ran the
/// command and what came of it: `changed`, `unchanged`, or `refused` (ADR-0045, `v5.0.0-16.2.1`).
fn event(
    kind: &'static str,
    actor: &Actor,
    outcome: &str,
    mut payload: Value,
) -> (&'static str, String) {
    payload["actor"] = json!(actor.as_str());
    payload["outcome"] = json!(outcome);
    (kind, payload.to_string())
}

/// An event whose reason decides its outcome: changed with none, and refused with one, which the payload names.
fn reasoned(
    kind: &'static str,
    actor: &Actor,
    reason: Option<&str>,
    mut payload: Value,
) -> (&'static str, String) {
    payload["reason"] = json!(reason);
    event(
        kind,
        actor,
        if reason.is_none() {
            "changed"
        } else {
            "refused"
        },
        payload,
    )
}

/// The yes, no, or nothing a lookup function answers in a column; no row at all is nothing too.
fn answered(rows: &[Row], name: &str) -> Result<Option<bool>, Error> {
    rows.first().map_or(Ok(None), |row| column(row, name))
}

/// The count a lookup function answers, or nothing for an admin who does not exist.
fn counted(rows: &[Row], name: &str) -> Result<Option<u64>, Error> {
    let ended: Option<i64> = rows.first().map_or(Ok(None), |row| column(row, name))?;
    ended.map(nonnegative).transpose()
}

/// A count read from a column, which must be a whole number that is not negative.
fn count(row: &Row, name: &str) -> Result<u64, Error> {
    column(row, name).and_then(nonnegative)
}

/// A count Identity's database answers, which it never writes negative: a negative one is a fault of storage, never
/// read as none.
fn nonnegative(count: i64) -> Result<u64, Error> {
    u64::try_from(count).map_err(|_| Error::Storage("a count is negative".to_string()))
}

/// Reads what a create found, and makes the event it records: changed when it added the
/// admin, and refused when the name was taken, naming
/// who holds it if the statement could see them.
fn creation(rows: &[Row], actor: &Actor) -> Decided<(i64, bool)> {
    let found = rows.first().map(added_from).transpose()?;
    Ok((found, Some(creation_event(found, actor))))
}

/// The event a create records for what it found.
fn creation_event(found: Option<(i64, bool)>, actor: &Actor) -> (&'static str, String) {
    let outcome = if matches!(found, Some((_, true))) {
        "changed"
    } else {
        "refused"
    };
    event(
        "identity.admin_created",
        actor,
        outcome,
        json!({"admin_id": found.map(|(id, _)| id)}),
    )
}

/// What a create returns: the new admin, or why there is none.
fn created(found: Option<(i64, bool)>) -> Result<AccountId, Error> {
    match found {
        Some((id, true)) => Ok(AccountId::new(id)),
        Some((id, false)) => Err(Error::Invalid(format!("admin {id} already has that name"))),
        None => Err(Error::Invalid(
            "another admin already has that name".to_string(),
        )),
    }
}

/// Reads what issuing a link came to, and makes the event it records: changed when a link
/// was issued, and refused otherwise, with the reason.
fn issuance(rows: &[Row], id: i64, actor: &Actor) -> Decided<Issue> {
    let issue = rows
        .first()
        .map_or(Ok(None), |row| column::<Option<String>>(row, "issued"))
        .and_then(|answer| answer.as_deref().map(issue_from).transpose())?;
    Ok((issue, Some(issuance_event(issue, id, actor))))
}

/// A stored address that is not plain is a storage failure, since only a plain one is ever written.
fn address_from(text: &str) -> Result<Address, Error> {
    Address::parse(text)
        .ok_or_else(|| Error::Storage("a stored email address is not plain".to_string()))
}

/// An answer Identity's database never writes is a storage failure, never a guess.
fn issue_from(text: &str) -> Result<Issue, Error> {
    Issue::parse(text).ok_or_else(|| Error::Storage(format!("issuing a link answered {text:?}")))
}

/// The event issuing a link records for what it came to.
fn issuance_event(issue: Option<Issue>, id: i64, actor: &Actor) -> (&'static str, String) {
    let reason = match issue {
        Some(Issue::Issued) => None,
        Some(Issue::Disabled) => Some("disabled"),
        Some(Issue::Joined) => Some("joined"),
        None => Some("unknown"),
    };
    reasoned(
        "identity.invite_issued",
        actor,
        reason,
        json!({"admin_id": id}),
    )
}

/// Whether a ceremony was kept: the link may have ended, or its admin changed, since it was read. The function
/// always answers one row, so none is a storage failure.
fn begun(rows: &[Row]) -> Result<bool, Error> {
    rows.first()
        .ok_or_else(answered_nothing)
        .and_then(|row| column(row, "begun"))
}

/// The admin a link names, with the user handle and name a registration needs.
fn invitee_from(row: &Row) -> Result<Invitee, Error> {
    Ok(Invitee {
        admin: AccountId::new(column(row, "account_id")?),
        user_handle: user_handle(row)?,
        name: column(row, "name")?,
    })
}

/// A ceremony taken to finish. A join always keeps its link, so one without is a storage failure.
fn ceremony_from(row: &Row) -> Result<TakenCeremony, Error> {
    let link: Option<Vec<u8>> = column(row, "link_hash")?;
    Ok(TakenCeremony {
        admin: AccountId::new(column(row, "account_id")?),
        link_hash: link
            .and_then(|link| link.try_into().ok())
            .ok_or_else(|| Error::Storage("a join ceremony has no link".to_string()))?,
        state: column(row, "state")?,
    })
}

/// Reads what redeeming a link came to, and makes the event it records.
fn redemption(
    rows: &[Row],
    realm: Realm,
    id: i64,
    credential: &[u8],
    actor: &Actor,
) -> Decided<Redemption> {
    let redemption = rows
        .first()
        .map_or(Ok(None), |row| column::<Option<String>>(row, "redeemed"))
        .and_then(|answer| answer.as_deref().map(redemption_from).transpose())?;
    Ok((
        redemption,
        Some(redemption_event(redemption, realm, id, credential, actor)),
    ))
}

/// The event a ceremony's outcome is recorded under, refused or not.
fn event_kind(kind: CeremonyKind) -> &'static str {
    match kind {
        CeremonyKind::Join => "identity.invite_redeemed",
        CeremonyKind::Login => "identity.logged_in",
        CeremonyKind::Addition => "identity.passkey_added",
    }
}

/// An answer Identity's database never writes is a storage failure, never a guess.
fn redemption_from(text: &str) -> Result<Redemption, Error> {
    Redemption::parse(text)
        .ok_or_else(|| Error::Storage(format!("redeeming a link answered {text:?}")))
}

/// The event redeeming a link records: changed when the passkey was stored, and refused otherwise, with the reason
/// and the credential ID, which is public, never a secret.
fn redemption_event(
    redemption: Option<Redemption>,
    realm: Realm,
    id: i64,
    credential: &[u8],
    actor: &Actor,
) -> (&'static str, String) {
    let reason = redemption.map_or(Some("unknown"), Redemption::reason);
    reasoned(
        "identity.invite_redeemed",
        actor,
        reason,
        naming(realm, id, json!({"credential": hex(credential)})),
    )
}

/// An admin as listed, with their passkeys and open link.
fn summary_from(row: &Row) -> Result<AdminSummary, Error> {
    let passkeys = count(row, "passkeys")?;
    let link_minutes = column(row, "link_minutes")
        .and_then(|minutes: Option<i64>| minutes.map(nonnegative).transpose())?;
    Ok(AdminSummary {
        id: AccountId::new(column(row, "id")?),
        name: column(row, "name")?,
        created_at: column(row, "created_at")?,
        disabled_at: column(row, "disabled_at")?,
        passkeys,
        link_minutes,
    })
}

/// The admin a create added, or the one already holding its name.
fn added_from(row: &Row) -> Result<(i64, bool), Error> {
    column(row, "id").and_then(|id| column(row, "created").map(|created| (id, created)))
}

/// What a disable did, or nothing for an admin who does not exist.
fn disabling_from(row: &Row) -> Result<Option<Disabling>, Error> {
    let done: Option<bool> = column(row, "done")?;
    let (sessions_ended, links_ended) = (count(row, "sessions_ended")?, count(row, "links_ended")?);
    Ok(done.map(|done| Disabling {
        done,
        sessions_ended,
        links_ended,
    }))
}

/// Reads what removing passkeys did, and makes the event it records: changed when it removed
/// any, unchanged when there were none, and refused for an admin who does not exist.
fn removing(rows: &[Row], id: i64, actor: &Actor) -> Decided<Removal> {
    let removal = rows.first().map(removal_from).transpose()?;
    Ok((
        removal,
        Some(event(
            "identity.passkeys_removed",
            actor,
            outcome(removal.map(|removal| removal.passkeys_removed > 0)),
            json!({
                "admin_id": id,
                "passkeys_removed": removal.map(|removal| removal.passkeys_removed),
                "sessions_ended": removal.map(|removal| removal.sessions_ended),
            }),
        )),
    ))
}

/// A login ceremony's state, if one was taken.
fn taken_state(rows: &[Row]) -> Result<Option<String>, Error> {
    rows.first().map(|row| column(row, "state")).transpose()
}

/// The passkey a credential names, with its admin and their user handle, which must be 16 bytes.
fn signer_from(row: &Row, credential: &[u8]) -> Result<Signer, Error> {
    Ok(Signer {
        credential: credential.to_vec(),
        admin: AccountId::new(column(row, "account_id")?),
        user_handle: user_handle(row)?,
        passkey: column(row, "passkey")?,
        disabled: column(row, "disabled")?,
    })
}

/// Reads what logging in came to, and makes the event it records: changed when a session
/// started, and refused otherwise, with the reason, the credential ID, which is public, the session's public ID,
/// and the passkey's flags. The function always answers one row, so none is a storage failure.
fn logging_in(
    rows: &[Row],
    realm: Realm,
    signer: &Signer,
    passkey: &str,
    actor: &Actor,
) -> Decided<Login> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let answer: Option<String> = column(row, "outcome")?;
    let login = answer.as_deref().map(login_from).transpose()?;
    let session = session_named(column(row, "session_id")?, login == Some(Login::SignedIn))?;
    let reason = match login {
        Some(Login::SignedIn) => None,
        Some(Login::Disabled) => Some("disabled"),
        Some(Login::Raced) => Some("raced"),
        None => Some("unknown"),
    };
    Ok((
        login,
        Some(reasoned(
            "identity.logged_in",
            actor,
            reason,
            naming(
                realm,
                signer.admin.get(),
                json!({
                    "credential": hex(&signer.credential),
                    "session": session,
                    "flags": flags(passkey),
                }),
            ),
        )),
    ))
}

/// A passkey's flags as stored, for the audit record: whether it may be backed up, whether it is, and whether its
/// registration verified the user. They come from the passkey Identity just verified, which is always JSON.
fn flags(passkey: &str) -> Value {
    let passkey: Value = serde_json::from_str(passkey).unwrap_or_default();
    let credential = &passkey["cred"];
    json!({
        "backup_eligible": credential["backup_eligible"],
        "backup_state": credential["backup_state"],
        "user_verified": credential["user_verified"],
    })
}

/// A lookup function that always answers one row answered none: a fault of storage, never a guess.
fn answered_nothing() -> Error {
    Error::Storage("a lookup that always answers answered nothing".to_string())
}

/// An answer Identity's database never writes is a storage failure, never a guess.
fn login_from(text: &str) -> Result<Login, Error> {
    Login::parse(text).ok_or_else(|| Error::Storage(format!("logging in answered {text:?}")))
}

/// Bytes as lowercase hexadecimal, as events record credential IDs.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// An account: an invitee's columns from its first row, and a passkey from each row that names one. A passkey
/// whose stored flags are missing is a fault of storage, never a guess.
fn account_from(rows: &[Row]) -> Result<Option<Account>, Error> {
    let Some(first) = rows.first() else {
        return Ok(None);
    };
    let invitee = invitee_from(first)?;
    let mut passkeys = Vec::new();
    for row in rows {
        if let Some(credential) = column(row, "credential_id")? {
            passkeys.push(HeldPasskey {
                credential,
                transports: column::<String>(row, "transports")?
                    .split_whitespace()
                    .map(str::to_string)
                    .collect(),
                backup_eligible: column(row, "backup_eligible")?,
                backup_state: column(row, "backup_state")?,
            });
        }
    }
    Ok(Some(Account {
        admin: invitee.admin,
        user_handle: invitee.user_handle,
        name: invitee.name,
        email: email_from(first)?,
        passkeys,
    }))
}

/// An account's stored email, if it has one, which must be a plain address.
fn email_from(row: &Row) -> Result<Option<Address>, Error> {
    column::<Option<String>>(row, "email")?
        .as_deref()
        .map(address_from)
        .transpose()
}

/// A stored user handle, which must be 16 bytes: `uuid_send` always writes 16, so any other length is a fault of
/// storage, never a guess.
fn user_handle(row: &Row) -> Result<[u8; 16], Error> {
    let bytes: Vec<u8> = column(row, "user_handle")?;
    bytes
        .try_into()
        .map_err(|_| Error::Storage("a user handle is not 16 bytes".to_string()))
}

/// An addition taken for a session: its admin and state, with the hashes it was taken by.
fn taken_addition(row: &Row, token: &[u8; 32], session: &[u8; 32]) -> Result<TakenAddition, Error> {
    let admin: i64 = column(row, "account_id")?;
    Ok(TakenAddition {
        token: *token,
        session: *session,
        admin: AccountId::new(admin),
        state: column(row, "state")?,
    })
}

/// Reads what adding a passkey came to, and makes the event it records: changed when the
/// passkey was stored, and refused otherwise, with the reason, the credential ID, the sessions it ended, the adding
/// session's public ID, and the passkey's flags. The function always answers one row, so none is a storage failure.
fn adding(
    rows: &[Row],
    realm: Realm,
    id: i64,
    passkey: &NewPasskey,
    actor: &Actor,
) -> Decided<Addition> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let (addition, ended) = added_and_ended(row)?;
    let session = session_named(
        column(row, "session_id")?,
        addition == Some(Addition::Added),
    )?;
    let reason = addition.map_or(Some("unknown"), Addition::reason);
    Ok((
        addition,
        Some(reasoned(
            "identity.passkey_added",
            actor,
            reason,
            naming(
                realm,
                id,
                json!({
                    "credential": hex(&passkey.credential_id),
                    "sessions_ended": ended,
                    "session": session,
                    "flags": flags(&passkey.passkey),
                }),
            ),
        )),
    ))
}

/// What adding a passkey answered, and how many of the admin's other live sessions it ended.
fn added_and_ended(row: &Row) -> Result<(Option<Addition>, u64), Error> {
    let answer: Option<String> = column(row, "added")?;
    let ended = nonnegative(column(row, "sessions_ended")?)?;
    Ok((answer.as_deref().map(addition_from).transpose()?, ended))
}

/// The public ID of the session a lookup says it started or acted for, which it must name; one it did not is a
/// fault of storage, never a record that names no session.
fn session_named(session: Option<String>, acted: bool) -> Result<Option<String>, Error> {
    if acted && session.is_none() {
        Err(Error::Storage(
            "a lookup that acted for a session named none".to_string(),
        ))
    } else {
        Ok(session)
    }
}

/// An answer Identity's database never writes is a storage failure, never a guess.
fn addition_from(text: &str) -> Result<Addition, Error> {
    Addition::parse(text)
        .ok_or_else(|| Error::Storage(format!("adding a passkey answered {text:?}")))
}

/// What removing passkeys did, from its answer.
fn removal_from(row: &Row) -> Result<Removal, Error> {
    Ok(Removal {
        passkeys_removed: count(row, "passkeys_removed")?,
        sessions_ended: count(row, "sessions_ended")?,
    })
}

/// The outcome of a change: it acted, it found nothing to do, or there was no such admin.
fn outcome(acted: Option<bool>) -> &'static str {
    match acted {
        Some(true) => "changed",
        Some(false) => "unchanged",
        None => "refused",
    }
}

/// Whether a limit admitted an attempt, and, if it did, the event `kind` that records it.
fn admitted_to_record(
    rows: &[Row],
    kind: &'static str,
    actor: &Actor,
    payload: &Value,
) -> Decided<bool> {
    let wait: Option<i64> = rows.first().map_or(Ok(None), |row| column(row, "wait"))?;
    let recorded = wait
        .is_none()
        .then(|| event(kind, actor, "refused", payload.clone()));
    Ok((Some(wait.is_none()), recorded))
}

/// A session as an admin's list shows it, by the id Postgres made for it.
fn listed(row: &Row) -> Result<ListedSession, Error> {
    Ok(ListedSession {
        id: SessionId(column(row, "id")?),
        started_at: column(row, "started_at")?,
        last_seen_at: column(row, "last_seen_at")?,
        device: column(row, "device")?,
        presented: column(row, "presented")?,
    })
}

/// What ending other sessions did, and its record: the admin, the session that asked by its public id, the one
/// it named, if any, and how many ended, or the reason it ended none, as storage gave it. Ending none at all is
/// unchanged, and any reason is refused. A reason Identity's database never writes, or none with no count, is a
/// storage failure, never a guess.
fn ending(rows: &[Row], realm: Realm, only: Option<&str>, actor: &Actor) -> Decided<Ending> {
    let row = rows.first().ok_or_else(answered_nothing)?;
    let who: Option<i64> = column(row, "who")?;
    let asking: Option<String> = column(row, "asking")?;
    let reason: Option<String> = column(row, "reason")?;
    let ended = counted(rows, "ended")?;
    // Storage counts only an ending it made, for a session it found, and gives a reason only for none.
    let found = who.is_some() && asking.is_some();
    let (answer, outcome) = match (reason.as_deref(), ended, found) {
        (None, Some(ended), true) => (Ending::Ended(ended), outcome(Some(ended > 0))),
        (Some("stale"), None, true) => (Ending::NotFresh, "refused"),
        (Some("ended" | "disabled"), None, false) => (Ending::NoSession, "refused"),
        _ => {
            return Err(Error::Storage(
                "ending other sessions answered no outcome Identity knows".to_string(),
            ));
        }
    };
    let payload = naming(
        realm,
        who,
        json!({"session": asking, "named": only, "ended": ended, "reason": reason}),
    );
    let recorded = event("identity.other_sessions_ended", actor, outcome, payload);
    Ok((Some(answer), Some(recorded)))
}

/// `payload` with the account it is about, under its realm's key, such as `admin_id`, so a record says whose
/// realm the account is in.
fn naming(realm: Realm, id: impl Into<Value>, mut payload: Value) -> Value {
    payload[format!("{}_id", realm.as_str())] = id.into();
    payload
}

/// What logging out did, and its record: a live session's ending names its account, at the device `actor` acted from,
/// and the session; one already spent, or none, records nothing, since the person ended nothing (#167).
fn logged_out(rows: &[Row], realm: Realm, actor: &Actor) -> Decided<bool> {
    let Some(row) = rows.first() else {
        return Ok((Some(false), None));
    };
    if !column::<bool>(row, "live")? {
        return Ok((Some(false), None));
    }
    let session: String = column(row, "session_id")?;
    let account = AccountId::new(column(row, "account_id")?);
    let named = Actor::browser(realm, Some(account), actor.device());
    let payload = naming(realm, account.get(), json!({ "session": session }));
    let recorded = event("identity.logged_out", &named, "changed", payload);
    Ok((Some(true), Some(recorded)))
}

/// A stored realm Identity does not know is an error, never a session in some default realm, and so is a session of
/// any realm but the store's own, which its lookups never return.
fn session_from(row: &Row, hash: &[u8; 32], own: Realm) -> Result<Session, Error> {
    let realm: String = column(row, "realm")?;
    let Some(known) = Realm::parse(&realm) else {
        return Err(Error::Storage(format!("unknown realm {realm:?}")));
    };
    if known != own {
        return Err(Error::Storage(format!(
            "a {realm} session from the {} store",
            own.as_str()
        )));
    }
    Ok(Session {
        hash: *hash,
        realm: known,
        admin: AccountId::new(column(row, "account_id")?),
        started_at: column(row, "started_at")?,
        proven_at: column(row, "proven_at")?,
        last_seen_at: column(row, "last_seen_at")?,
        ends_at: column(row, "ends_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(test)]
    mod support {
        use tetsu_postgres::Pool;
        use tetsu_postgres::test_support::{TestDatabase, migrated_database};

        /// A pool logged in as the application role, over a fresh database Identity has migrated, kept while
        /// the test runs.
        pub async fn migrated() -> (Pool, TestDatabase) {
            let database = migrated_database(&[&crate::Identity])
                .await
                .expect("a migrated test database");
            let pool = tetsu_postgres::pool(&database.as_app()).expect("a pool");
            (pool, database)
        }

        /// Who runs the admin command in these tests.
        pub fn actor() -> crate::Actor {
            crate::Actor::parse("kurt@workstation").expect("an actor")
        }
    }

    /// The login flow's text with its comments removed, so a check reads only what Postgres runs.
    fn code(sql: &str) -> String {
        sql.lines()
            .map(|line| line.split_once("--").map_or(line, |(code, _)| code))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Each function 0001 creates for admins alone, schema-qualified; the session limits, the passkey cap, and the
    /// isolation guard serve every realm.
    fn admin_functions() -> Vec<String> {
        const SHARED: [&str; 4] = [
            "absolute_limit",
            "idle_limit",
            "passkey_cap",
            "require_read_committed",
        ];
        include_str!("../../migrations/0001_admins.sql")
            .lines()
            .filter_map(|line| line.strip_prefix("CREATE FUNCTION "))
            .filter_map(|rest| rest.split_once('(').map(|(name, _)| name))
            .filter(|name| !SHARED.contains(name))
            .map(|name| format!("identity.{name}"))
            .collect()
    }

    /// Staff's copy of the login flow names nothing of the admin realm's: no table, whole or unqualified, and no
    /// function, shared or admins' own, in any case, so none of its functions reaches an admin's row (ADR-0091).
    #[test]
    fn staff_login_names_nothing_of_the_admins() {
        let admins = admin_functions();
        assert!(
            admins.contains(&"identity.redeem_invite".to_string()),
            "{admins:?}"
        );
        let mut forbidden: Vec<&str> = STAFF.iter().map(|(from, _)| *from).collect();
        forbidden.extend(admins.iter().map(String::as_str));
        forbidden.extend([
            "admins",
            "admin_sessions",
            "passkeys",
            "ceremonies",
            "invites",
        ]);
        assert_eq!(
            tetsu_postgres::leftovers(&code(&STAFF_LOGIN).to_lowercase(), &forbidden),
            Vec::<&str>::new()
        );
    }

    /// Migration 15 is stored as rendered, and an applied migration never changes, so a change to the login flow,
    /// the swaps, or the renderer that alters it fails here before any database refuses it.
    #[test]
    fn the_rendered_staff_login_is_pinned() {
        use sha2::{Digest, Sha256};
        let digest =
            Sha256::digest(STAFF_LOGIN.as_bytes())
                .iter()
                .fold(String::new(), |mut hex, byte| {
                    write!(hex, "{byte:02x}").expect("writes to a string");
                    hex
                });
        assert_eq!(
            digest,
            "e51b8592d8e94f380af9055d9b03a91f0dfbec15946aa0a55f4c8cd2e4fe0900"
        );
    }

    /// Staff's statements, as their store runs them, name nothing of the admins' either: each calls only staff's
    /// functions, and the two staff write apart call only staff's own.
    #[test]
    fn staff_statements_name_nothing_of_the_admins() {
        let queries = Staff::queries();
        let mut forbidden: Vec<&str> = STAFF.iter().map(|(from, _)| *from).collect();
        let admins = admin_functions();
        forbidden.extend(admins.iter().map(String::as_str));
        for statement in [
            queries.use_session,
            queries.session_left,
            queries.log_out,
            queries.invitee,
            queries.begin_join,
            queries.take_ceremony,
            queries.redeem,
            queries.business.unwrap_or_default(),
            queries.begin_login,
            queries.take_login,
            queries.signer,
            queries.login,
            queries.account,
            queries.adder,
            queries.sessions_of,
            queries.end_other_sessions,
            queries.begin_addition,
            queries.take_addition,
            queries.add_passkey,
        ] {
            assert!(statement.contains("identity.staff_"), "{statement}");
            assert_eq!(
                tetsu_postgres::leftovers(&code(statement).to_lowercase(), &forbidden),
                Vec::<&str>::new(),
                "{statement}"
            );
        }
    }

    /// Every swap names something the admin realm's login flow holds, so the list holds no stale name.
    #[test]
    fn every_staff_swap_is_used() {
        let froms: Vec<&str> = STAFF.iter().map(|(from, _)| *from).collect();
        assert_eq!(tetsu_postgres::leftovers(&code(LOGIN_FLOW), &froms), froms);
    }

    /// A commit Postgres refused was rolled back, so it is a storage failure, never sorted as worth retrying.
    #[tokio::test]
    async fn a_refused_commit_is_a_storage_failure() {
        let database = tetsu_postgres::test_support::fresh_database()
            .await
            .expect("a test database");
        let client = tetsu_postgres::connect(&database).await.expect("connects");
        let error = client.batch_execute("SELEC").await.expect_err("refused");
        assert_eq!(
            commit_failed(&error),
            Error::Storage("commit refused: syntax error at or near \"SELEC\"".to_string())
        );
    }

    /// A realm whose invites are global looks up no business, even with no database to ask; one whose invites each
    /// business keeps asks, and a database it cannot reach is an error, never a business of none.
    #[tokio::test]
    async fn a_business_is_looked_up_only_where_businesses_keep_invites() {
        let settings = tetsu_postgres::Settings::from_values(
            "postgres://tetsu@127.0.0.1:1/none",
            Some("disable"),
        );
        let unreachable = tetsu_postgres::pool(&settings).expect("a pool");
        assert_eq!(business_of(&unreachable, None, &[0; 32]).await, Ok(None));
        assert!(
            business_of(&unreachable, Some("SELECT 1 AS tenant_id"), &[0; 32])
                .await
                .is_err()
        );
    }

    /// Identity holds no row a caller takes by its value, so nothing it stores can be taken today; were one, it
    /// would be a storage failure. Only a temporary failure is worth retrying.
    #[test]
    fn each_failure_has_its_error() {
        assert_eq!(
            failed(Failure::Temporary("dropped".to_string())),
            Error::Unavailable("dropped".to_string())
        );
        assert_eq!(
            failed(Failure::Permanent("refused".to_string())),
            Error::Storage("refused".to_string())
        );
        assert_eq!(
            failed(Failure::Taken {
                constraint: None,
                message: "taken".to_string()
            }),
            Error::Storage("taken".to_string())
        );
    }

    /// Issuing a link records what it came to and why, in this one build, which llvm-cov scores on its own, and
    /// an answer the database never writes is a storage failure.
    #[test]
    fn issuing_a_link_records_what_it_came_to() {
        let recorded = |issue| {
            let (kind, payload) = issuance_event(issue, 7, &support::actor());
            let payload: serde_json::Value = serde_json::from_str(&payload).expect("JSON");
            (kind, payload["outcome"].clone(), payload["reason"].clone())
        };
        let kind = "identity.invite_issued";
        assert_eq!(
            recorded(Some(Issue::Issued)),
            (kind, json!("changed"), json!(null))
        );
        assert_eq!(
            recorded(Some(Issue::Disabled)),
            (kind, json!("refused"), json!("disabled"))
        );
        assert_eq!(
            recorded(Some(Issue::Joined)),
            (kind, json!("refused"), json!("joined"))
        );
        assert_eq!(recorded(None), (kind, json!("refused"), json!("unknown")));
        assert_eq!(issue_from("joined"), Ok(Issue::Joined));
        assert_eq!(
            issue_from("maybe"),
            Err(Error::Storage(
                "issuing a link answered \"maybe\"".to_string()
            ))
        );
    }

    /// Issuing a staff invite reads each answer the database writes, records it, and takes any other answer, or none,
    /// as a storage failure.
    #[tokio::test]
    async fn issuing_a_staff_invite_reads_every_answer() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let mut seen = Vec::new();
        for outcome in ["issued", "disabled", "member", "maybe"] {
            let sql = format!(
                "SELECT '{outcome}'::text AS outcome, 7::bigint AS invited, true AS created, false AS renamed"
            );
            let rows = client.query(&sql, &[]).await.expect("answers");
            seen.push(
                staff_issuance(&rows, BusinessId::new(3), Role::Owner, &support::actor()).map(
                    |(issue, event)| {
                        let payload: Value =
                            serde_json::from_str(&event.expect("an event").1).expect("JSON");
                        (issue, payload["outcome"].clone(), payload["reason"].clone())
                    },
                ),
            );
        }
        let issued = StaffIssue::Issued {
            staff: AccountId::new(7),
            created: true,
            renamed: false,
        };
        let refused = |issue, reason| Ok((Some(issue), json!("refused"), json!(reason)));
        assert_eq!(
            seen,
            [
                Ok((Some(issued), json!("changed"), json!(null))),
                refused(StaffIssue::Disabled, "disabled"),
                refused(StaffIssue::Member, "member"),
                Err(Error::Storage(
                    "issuing a staff invite answered \"maybe\"".to_string()
                )),
            ]
        );
        assert_eq!(
            staff_issuance(&[], BusinessId::new(3), Role::Owner, &support::actor()),
            Err(answered_nothing())
        );
    }

    /// Accepting an invite reads each answer the database writes and records it, changed, unchanged, or refused with
    /// its reason, and takes any other answer, or none, as a storage failure.
    #[tokio::test]
    async fn accepting_an_invite_reads_every_answer() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let mut seen = Vec::new();
        for outcome in "accepted member logged_out disabled stale expired other maybe".split(' ') {
            let rows = client
                .query(&format!("SELECT '{outcome}'::text AS outcome"), &[])
                .await
                .expect("answers");
            seen.push(
                acceptance(&rows, 7, &support::actor()).map(|(accepted, event)| {
                    let payload: Value =
                        serde_json::from_str(&event.expect("an event").1).expect("JSON");
                    (
                        accepted,
                        payload["outcome"].clone(),
                        payload["reason"].clone(),
                    )
                }),
            );
        }
        let refused = |accepted, reason| Ok((Some(accepted), json!("refused"), json!(reason)));
        assert_eq!(
            seen,
            [
                Ok((Some(Acceptance::Accepted), json!("changed"), json!(null))),
                Ok((Some(Acceptance::Member), json!("unchanged"), json!(null))),
                refused(Acceptance::LoggedOut, "logged_out"),
                refused(Acceptance::Disabled, "disabled"),
                refused(Acceptance::Stale, "stale"),
                refused(Acceptance::Expired, "expired"),
                refused(Acceptance::Other, "other"),
                Err(Error::Storage(
                    "accepting an invite answered \"maybe\"".to_string()
                )),
            ]
        );
        assert_eq!(
            acceptance(&[], 7, &support::actor()),
            Err(answered_nothing())
        );
    }

    /// An invite that gives a role Identity never writes is a storage failure, never a guess.
    #[tokio::test]
    async fn an_invite_with_an_unknown_role_is_a_storage_failure() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let unknown = client
            .query(
                "SELECT 3::bigint AS tenant_id, 'janitor'::text AS role_name, false AS joined",
                &[],
            )
            .await
            .expect("answers");
        assert_eq!(
            invitation_from(&unknown[0]),
            Err(Error::Storage(
                "an invite gives the role \"janitor\"".to_string()
            ))
        );
        let good = ["3::bigint", "'owner'::text", "false"];
        let columns = ["tenant_id", "role_name", "joined"];
        for at in 0..columns.len() {
            let mut values = good;
            values[at] = "1::integer";
            let rows = selected(&client, &values, &columns).await;
            let why = invitation_from(&rows[0]).unwrap_err().to_string();
            assert_eq!(why.split(':').next(), Some("storage failed"), "{why}");
        }
        let rows = client
            .query("SELECT 1 AS outcome", &[])
            .await
            .expect("answers");
        let why = acceptance(&rows, 7, &support::actor())
            .map(drop)
            .unwrap_err()
            .to_string();
        assert_eq!(why.split(':').next(), Some("storage failed"), "{why}");
    }

    /// The one row that selecting these values as these columns answers.
    async fn selected(
        client: &deadpool_postgres::Object,
        values: &[&str],
        columns: &[&str],
    ) -> Vec<Row> {
        let select = values
            .iter()
            .zip(columns)
            .map(|(value, column)| format!("{value} AS {column}"))
            .collect::<Vec<_>>()
            .join(", ");
        client
            .query(&format!("SELECT {select}"), &[])
            .await
            .expect("answers")
    }

    /// A change on the Team page reads each answer the database writes, and takes any other as a storage failure; an
    /// invite from it does too.
    #[tokio::test]
    async fn a_team_change_reads_only_the_answers_storage_writes() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let changed = |outcome: &str| {
            let client = &client;
            let sql = format!("SELECT '{outcome}'::text AS outcome");
            async move {
                let rows = client.query(&sql, &[]).await.expect("answers");
                team_changed(
                    &rows,
                    "identity.staff_removed",
                    "removed",
                    json!({}),
                    &support::actor(),
                )
                .map(|(change, _)| change)
            }
        };
        assert_eq!(changed("removed").await, Ok(Some(TeamChange::Done)));
        assert_eq!(
            changed("maybe").await,
            Err(Error::Storage(
                "a change to a team answered \"maybe\"".to_string()
            ))
        );
        let sql = "SELECT 'maybe'::text AS outcome, 7::bigint AS invited";
        let rows = client.query(sql, &[]).await.expect("answers");
        assert_eq!(
            sent_from_team(&rows, Role::Owner, &support::actor()).map(|(sent, _)| sent),
            Err(Error::Storage(
                "inviting from a team answered \"maybe\"".to_string()
            ))
        );
    }

    /// Whether a result failed as storage does, read from what it says, so the test takes no branch of its own.
    fn storage_failure<T>(result: Result<T, Error>) -> bool {
        result
            .err()
            .is_some_and(|error| error.to_string().starts_with("storage failed"))
    }

    /// A set of codes, or a new set's answer, with a column of the wrong type is a storage failure.
    #[tokio::test]
    async fn a_code_set_of_the_wrong_type_is_a_storage_failure() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let set = ["now()", "now()", "10::bigint"];
        let columns = ["made_at", "saved_at", "unused"];
        assert!(code_set_from(&selected(&client, &set, &columns).await[0]).is_ok());
        for at in 0..set.len() {
            let mut values = set;
            values[at] = "'x'::text";
            let rows = selected(&client, &values, &columns).await;
            assert!(storage_failure(code_set_from(&rows[0])), "{at}");
        }
        let columns = ["set_id", "replaced"];
        let made = selected(&client, &["'s'::text", "true"], &columns).await;
        assert!(made_from(&made[0]).is_ok());
        for values in [["1", "true"], ["'s'::text", "1"]] {
            let rows = selected(&client, &values, &columns).await;
            assert!(storage_failure(made_from(&rows[0])), "{values:?}");
        }
    }

    /// A Team page row of the wrong type, in any column, or naming a role Identity never writes, is a storage
    /// failure, never a guess; so is an answer with no row, or of the wrong type, to a change or an invite.
    #[tokio::test]
    async fn a_team_answer_of_the_wrong_type_is_a_storage_failure() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let member = [
            "7::bigint",
            "'Ada'::text",
            "'ada@example.com'::text",
            "'owner'::text",
            "now()",
            "now()",
        ];
        let columns = [
            "staff_id",
            "name",
            "email",
            "role_name",
            "joined_at",
            "last_seen_at",
        ];
        for (at, wrong) in ["1", "1", "1", "1", "1", "1"].into_iter().enumerate() {
            let mut values = member;
            values[at] = wrong;
            let rows = selected(&client, &values, &columns).await;
            assert!(storage_failure(member_from(&rows[0])), "{at}");
        }
        let invite = [
            "'01900000-0000-7000-8000-000000000001'::text",
            "7::bigint",
            "'ada@example.com'::text",
            "'owner'::text",
            "now()",
        ];
        let columns = ["invite_id", "staff_id", "email", "role_name", "ends_at"];
        for (at, wrong) in ["1", "1", "1", "1", "1"].into_iter().enumerate() {
            let mut values = invite;
            values[at] = wrong;
            let rows = selected(&client, &values, &columns).await;
            assert!(storage_failure(open_invite_from(&rows[0])), "{at}");
        }
    }

    /// An answer with no row, or of the wrong type, to a Team page change or invite, or to a staff member's
    /// businesses, is a storage failure.
    #[tokio::test]
    async fn a_team_change_answer_of_the_wrong_type_is_a_storage_failure() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let chef = selected(&client, &["'chef'::text"], &["role_name"]).await;
        let read = role_in(&chef[0], "role_name");
        assert_eq!(
            read,
            Err(Error::Storage("a staff role is \"chef\"".to_string()))
        );
        let actor = support::actor();
        let none = team_changed(&[], "identity.staff_removed", "removed", json!({}), &actor);
        assert!(storage_failure(none));
        let wrong = selected(&client, &["1"], &["outcome"]).await;
        let changed = team_changed(
            &wrong,
            "identity.staff_removed",
            "removed",
            json!({}),
            &actor,
        );
        assert!(storage_failure(changed));
        assert!(storage_failure(sent_from_team(&[], Role::Owner, &actor)));
        assert!(storage_failure(sent_from_team(&wrong, Role::Owner, &actor)));
        let issued = selected(
            &client,
            &["'issued'::text", "7::integer"],
            &["outcome", "invited"],
        )
        .await;
        assert!(storage_failure(sent_from_team(
            &issued,
            Role::Owner,
            &actor
        )));
        let held = ["3::bigint", "'owner'::text"];
        let columns = ["tenant_id", "role_name"];
        for (at, wrong) in ["'3'::text", "'chef'::text"].into_iter().enumerate() {
            let mut values = held;
            values[at] = wrong;
            let rows = selected(&client, &values, &columns).await;
            assert!(storage_failure(membership_from(&rows[0])), "{wrong}");
        }
        let bad = selected(&client, &["1"], &["staff_id"]).await;
        assert!(storage_failure(team_from(&bad, &[])));
        assert!(storage_failure(team_from(&[], &bad)));
    }

    /// An address's answer of the wrong type, or one Identity's database never gives, is a storage failure, never a
    /// guess; so is no row where one is always answered.
    #[tokio::test]
    async fn an_address_answer_of_the_wrong_type_is_a_storage_failure() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        for (at, wrong) in ["1", "1"].into_iter().enumerate() {
            let mut values = ["'a@b.example'::text", "NULL::text"];
            values[at] = wrong;
            let rows = selected(&client, &values, &["email", "pending"]).await;
            assert!(storage_failure(notification_from(&rows[0])), "{at}");
        }
        assert!(storage_failure(asked_from(&[])));
        assert!(storage_failure(removed_from(&[])));
        assert!(storage_failure(confirmed_from(&[])));
        for (outcome, wait) in [
            ("1", "NULL::bigint"),
            ("'odd'::text", "NULL::bigint"),
            ("'limited'::text", "'1'::text"),
        ] {
            let rows = selected(&client, &[outcome, wait], &["outcome", "wait"]).await;
            assert!(storage_failure(asked_from(&rows)), "{outcome} {wait}");
        }
        for (outcome, replaced) in [
            ("1", "false"),
            ("'odd'::text", "false"),
            ("'confirmed'::text", "1"),
        ] {
            let rows = selected(&client, &[outcome, replaced], &["outcome", "replaced"]).await;
            assert!(
                storage_failure(confirmed_from(&rows)),
                "{outcome} {replaced}"
            );
        }
    }

    /// A staff invite's answer of the wrong type, in any column, is a storage failure, never a guess.
    #[tokio::test]
    async fn a_staff_invite_answer_of_the_wrong_type_is_a_storage_failure() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        let good = ["'issued'::text", "7::bigint", "true", "false"];
        let columns = ["outcome", "invited", "created", "renamed"];
        for (at, wrong) in ["1", "7::integer", "1", "1"].into_iter().enumerate() {
            let mut values = good;
            values[at] = wrong;
            let rows = selected(&client, &values, &columns).await;
            let why = staff_issuance(&rows, BusinessId::new(3), Role::Owner, &support::actor())
                .map(drop)
                .unwrap_err()
                .to_string();
            assert_eq!(
                why.split(':').nth(1).map(str::trim),
                Some(format!("error deserializing column {at}").as_str()),
                "{why}"
            );
        }
    }

    /// A create says what it found and records it, in this one build, which llvm-cov scores on its own: an
    /// admin added, a name another holds, or a name taken by one it cannot yet see.
    #[test]
    fn a_create_reports_and_records_what_it_found() {
        assert_eq!(created(Some((1, true))), Ok(AccountId::new(1)));
        assert_eq!(
            created(Some((1, false))),
            Err(Error::Invalid("admin 1 already has that name".to_string()))
        );
        assert_eq!(
            created(None),
            Err(Error::Invalid(
                "another admin already has that name".to_string()
            ))
        );
        let recorded = |found| {
            let (kind, payload) = creation_event(found, &support::actor());
            let payload: serde_json::Value = serde_json::from_str(&payload).expect("JSON");
            (
                kind,
                payload["outcome"].clone(),
                payload["admin_id"].clone(),
            )
        };
        assert_eq!(
            recorded(Some((1, true))),
            ("identity.admin_created", json!("changed"), json!(1))
        );
        assert_eq!(
            recorded(Some((1, false))),
            ("identity.admin_created", json!("refused"), json!(1))
        );
        assert_eq!(
            recorded(None),
            ("identity.admin_created", json!("refused"), json!(null))
        );
    }

    /// A create's answer with a column of the wrong type is a storage failure, whichever column it is.
    #[tokio::test]
    async fn a_create_answer_of_the_wrong_type_is_a_storage_failure() {
        let (pool, _database) = support::migrated().await;
        let client = pool.get().await.expect("a connection");
        for (answer, column, rust, postgres) in [
            ("SELECT 1::integer AS id, true AS created", 0, "i64", "int4"),
            ("SELECT 1::bigint AS id, 1 AS created", 1, "bool", "int4"),
        ] {
            let rows = client.query(answer, &[]).await.expect("answers");
            assert_eq!(
                added_from(&rows[0]),
                Err(Error::Storage(format!(
                    "error deserializing column {column}: cannot convert between the Rust type `{rust}` and the \
                     Postgres type `{postgres}`"
                )))
            );
        }
    }

    /// A create whose answer cannot be read is a storage failure, in this one build, which llvm-cov scores on its
    /// own, and the admin it added is undone.
    #[tokio::test]
    async fn a_create_answer_that_cannot_be_read_is_a_storage_failure() {
        let (pool, database) = support::migrated().await;
        let db_admin = tetsu_postgres::connect(&database).await.expect("connects");
        db_admin
            .batch_execute("ALTER TABLE identity.admins ALTER COLUMN id TYPE integer")
            .await
            .expect("alters");
        let admins = Accounts::new(PostgresAdmins::new(pool));
        let failed = admins
            .create(
                &PersonName::parse("Kurt Medley").expect("a name"),
                None,
                &support::actor(),
            )
            .await;
        assert_eq!(
            failed,
            Err(Error::Storage(
                "error deserializing column 0: cannot convert between the Rust type `i64` and the Postgres type \
                 `int4`"
                    .to_string()
            ))
        );
        let left = db_admin
            .query_one("SELECT count(*) FROM identity.admins", &[])
            .await
            .expect("counts");
        assert_eq!(left.try_get::<_, i64>(0).expect("a count"), 0);
    }

    /// A disabled admin is issued no link, and told apart from one who does not exist.
    #[tokio::test]
    async fn a_disabled_admin_is_issued_no_link() {
        let (pool, _database) = support::migrated().await;
        let admins = Accounts::new(PostgresAdmins::new(pool));
        let kurt = admins
            .create(
                &PersonName::parse("Kurt Medley").expect("a name"),
                None,
                &support::actor(),
            )
            .await
            .expect("creates");
        admins
            .disable(kurt, &support::actor())
            .await
            .expect("disables");
        assert_eq!(
            admins.invite(kurt, &support::actor()).await.map(drop),
            Err(Error::Invalid(format!("no enabled admin {}", kurt.get())))
        );
    }

    /// An admin who holds a passkey is issued no link, in this one build, which llvm-cov scores on its own, and
    /// an answer the database never writes is a storage failure.
    #[tokio::test]
    async fn a_joined_admin_is_issued_no_link() {
        let (pool, database) = support::migrated().await;
        let admins = Accounts::new(PostgresAdmins::new(pool));
        let lee = admins
            .create(
                &PersonName::parse("Lee Park").expect("a name"),
                None,
                &support::actor(),
            )
            .await
            .expect("creates");
        let db_admin = tetsu_postgres::connect(&database).await.expect("connects");
        db_admin
            .execute(
                "INSERT INTO identity.passkeys (credential_id, admin_id, passkey, created_at)
                 VALUES (sha256('lee'::bytea), $1, '{}', now())",
                &[&lee.get()],
            )
            .await
            .expect("stores a passkey");
        assert_eq!(
            admins.invite(lee, &support::actor()).await.map(drop),
            Err(Error::Invalid(format!(
                "admin {} has a passkey already, and adds another after logging in",
                lee.get()
            )))
        );
        db_admin
            .batch_execute(
                "DROP FUNCTION identity.issue_invite(bytea, bigint);
                 CREATE FUNCTION identity.issue_invite(bytea, bigint) RETURNS text
                 LANGUAGE sql AS 'SELECT ''maybe''::text';
                 GRANT EXECUTE ON FUNCTION identity.issue_invite(bytea, bigint) TO tetsu_identity",
            )
            .await
            .expect("replaces");
        assert_eq!(
            admins.invite(lee, &support::actor()).await.map(drop),
            Err(Error::Storage(
                "issuing a link answered \"maybe\"".to_string()
            ))
        );
    }

    /// Every path through issuing a link, in this one build, which llvm-cov scores on its own: no random source,
    /// a link issued, an unknown admin, and a database that refuses.
    #[tokio::test]
    async fn every_path_through_issuing_a_link() {
        let (pool, database) = support::migrated().await;
        let failing = Accounts::with_fill(PostgresAdmins::new(pool.clone()), |_| {
            Err(getrandom::Error::UNSUPPORTED)
        });
        let kurt = failing
            .create(
                &PersonName::parse("Kurt Medley").expect("a name"),
                None,
                &support::actor(),
            )
            .await
            .expect("creates");
        assert_eq!(
            failing.invite(kurt, &support::actor()).await.map(drop),
            Err(Error::Unavailable(format!(
                "no secure random source: {}",
                getrandom::Error::UNSUPPORTED
            )))
        );
        let working = Accounts::with_fill(PostgresAdmins::new(pool), getrandom::fill);
        assert!(working.invite(kurt, &support::actor()).await.is_ok());
        assert_eq!(
            working
                .invite(AccountId::new(i64::MAX), &support::actor())
                .await
                .map(drop),
            Err(Error::Invalid(format!("no admin {}", i64::MAX)))
        );
        tetsu_postgres::connect(&database)
            .await
            .expect("connects")
            .batch_execute(
                "REVOKE EXECUTE ON FUNCTION identity.issue_invite(bytea, bigint) FROM tetsu_identity",
            )
            .await
            .expect("revokes");
        assert_eq!(
            working.invite(kurt, &support::actor()).await.map(drop),
            Err(Error::Storage(
                "permission denied for function issue_invite".to_string()
            ))
        );
    }
}
