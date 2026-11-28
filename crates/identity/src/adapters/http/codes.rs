//! A staff member's recovery codes page (ADR-0041, ADR-0097), at `/settings/recovery-codes` on the staff host. A
//! staff member with no saved set is sent here from their other pages. Making a set is a form, whose answer shows the
//! ten codes once, with Download, Copy, and Print from the page's island; a box saying they are saved, then
//! Continue, saves the set. A set may be made after a passkey login in the last ten minutes, or, for a first set, in
//! the ten minutes after joining; otherwise the page asks the person to log in again.

use super::{
    Codes, Extension, HeaderMap, IntoResponse, MethodRouter, Posted, REALM, Response, Served,
    Shared, Shell, State, Template, browser, field, fresh, page, refused_form, return_to,
    see_other, unavailable_page, viewer,
};
use crate::domain::{
    CODES_IN_SET, CodeSet, FailedCheck, MadeCodes, RecoveryCode, Session, SessionId,
};
use crate::ports::StaffStore;
use axum::body::Bytes;
use axum::routing::{get, post};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tetsu_kernel::Requester;

/// The codes page, where making a set posts too.
pub(super) const CODES: &str = "/settings/recovery-codes";
/// Where saving a set posts.
pub(super) const SAVE: &str = "/settings/recovery-codes/save";

/// How long after joining a session may make a first set, as after a passkey login (ADR-0097). The database decides;
/// the page uses it only to offer the button.
const AFTER_JOINING: Duration = Duration::from_mins(10);

/// The codes page's routes, which staff's merge.
pub(super) fn routes<S: StaffStore + Send + Sync + 'static>() -> axum::Router<Arc<Served<S>>> {
    axum::Router::new()
        .route(
            CODES,
            get(codes_page::<S>).merge(form_route::<S>(Step::Make)),
        )
        .route(SAVE, form_route::<S>(Step::Save))
}

/// A staff member's set of codes, for their pages to read (ADR-0097).
pub(super) fn held<'a, S: StaffStore + Send + Sync>(
    served: &'a Served<S>,
    session: &'a Session,
) -> super::Coded<'a> {
    Box::pin(async move { served.admins.codes(session).await.map(Codes::Held) })
}

#[derive(Template)]
#[template(path = "account_recovery_codes.html")]
struct CodesPage {
    shell: Shell,
    codes_script: &'static str,
    /// The set just made, shown once; none before one is made.
    made: Option<Made>,
    /// Whether the session may make a set now, which the page offers; otherwise it asks for a login.
    may_make: bool,
    /// How many codes a set holds, as the page says it.
    count: usize,
    /// Where logging in again posts: logging out, then back here.
    again: String,
}

/// A set as the page shows it once: its public id, which saving it names, and its codes in groups.
struct Made {
    set: String,
    codes: Vec<String>,
}

through_shell!(CodesPage);

/// Whether `session` may make a set now: one a passkey proved in the last ten minutes, or, while the person has no
/// saved set, one joining began that recently (ADR-0097).
fn may_make(session: &Session, set: Option<CodeSet>, now: SystemTime) -> bool {
    let saved = set.is_some_and(|set| set.saved);
    let joined = now
        .duration_since(session.started_at())
        .map_or(true, |age| age < AFTER_JOINING);
    fresh(session.proven_at(), now) || (session.proven_at().is_none() && !saved && joined)
}

/// The codes page before a set is made. A staff member whose set is saved goes to Security, which lists it.
async fn codes_page<S: StaffStore>(State(served): Shared<S>, headers: HeaderMap) -> Response {
    shown(&served, &headers, None).await
}

/// The codes page for the person a request comes from, showing `made` once, if a set was just made.
async fn shown<S: StaffStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    made: Option<MadeCodes>,
) -> Response {
    let web = &served.web;
    let (session, _, person) = match viewer(served, headers).await {
        Ok(Some(viewer)) => viewer,
        Ok(None) => return see_other(&return_to(&REALM, CODES)),
        Err(error) => {
            return unavailable_page(web, headers, "could not show a person's codes", &error);
        }
    };
    let set = person.codes.set();
    if made.is_none() && set.is_some_and(|set| set.saved) {
        return see_other(REALM.security);
    }
    let codes_page = CodesPage {
        codes_script: web.codes_script,
        may_make: may_make(&session, set, SystemTime::now()),
        count: CODES_IN_SET,
        again: format!("{}?next={CODES}", REALM.logout),
        made: made.map(|made| Made {
            set: made.set.as_str().to_string(),
            codes: made.codes.iter().map(RecoveryCode::grouped).collect(),
        }),
        shell: Shell::of::<S>(web, headers, person, CODES),
    };
    // The admin pages' `same-origin` stands: `no-referrer` here would send this page's forms with `Origin: null`,
    // which the origin check refuses, so no one could make codes or log out from it.
    page(&codes_page)
}

/// A form the codes page posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Make,
    Save,
}

impl Step {
    /// The route the form posts to, as a refused request's record names it.
    const fn route(self) -> &'static str {
        match self {
            Self::Make => CODES,
            Self::Save => SAVE,
        }
    }
}

fn form_route<S: StaffStore + Send + Sync + 'static>(step: Step) -> MethodRouter<Arc<Served<S>>> {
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
            stepped(&served, &form, step).await
        },
    )
}

/// A codes page form: checked as every change is, so a request from elsewhere or without its session's form token
/// is refused, and one whose session has ended goes to log in. Making answers with the page showing the new set;
/// saving goes to Security once the set is saved, and back here otherwise.
async fn stepped<S: StaffStore>(served: &Served<S>, form: &Posted<'_>, step: Step) -> Response {
    let at = super::FormRoute {
        route: step.route(),
        back: CODES,
        what: "could not change a person's codes",
        gated: false,
    };
    let checked = match super::form_session(served, form, &at).await {
        Ok(checked) => checked,
        Err(answer) => return answer.into_response(),
    };
    let session = checked.session();
    match step {
        Step::Make => make(served, form.headers, session).await,
        Step::Save => save(served, form, session).await,
    }
}

/// Makes a set in the session's name and shows it once, or returns to the page when the session may not.
async fn make<S: StaffStore>(
    served: &Served<S>,
    headers: &HeaderMap,
    session: &Session,
) -> Response {
    let actor = browser(S::REALM, headers, Some(session.admin()));
    match served.admins.make_codes(session, &actor).await {
        Ok(Some(made)) => shown(served, headers, Some(made)).await,
        Ok(None) => see_other(CODES),
        Err(error) => unavailable_page(
            &served.web,
            headers,
            "could not make a person's codes",
            &error,
        ),
    }
}

/// Saves the set the form names once its box is ticked: a form naming no set in the form a set's id takes is
/// refused, and an unticked box, or a set saved already or replaced, returns to the page.
async fn save<S: StaffStore>(served: &Served<S>, form: &Posted<'_>, session: &Session) -> Response {
    let Posted {
        from,
        headers,
        body,
    } = *form;
    let Some(set) = field(body, "set").and_then(SessionId::parse) else {
        return refused_form(served, from, headers, SAVE, FailedCheck::Field).await;
    };
    if field(body, "saved") != Some("yes") {
        return see_other(CODES);
    }
    let actor = browser(S::REALM, headers, Some(session.admin()));
    match served.admins.save_codes(session, &set, &actor).await {
        Ok(true) => see_other(REALM.security),
        Ok(false) => see_other(CODES),
        Err(error) => unavailable_page(
            &served.web,
            headers,
            "could not save a person's codes",
            &error,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{AccountId, Realm};

    fn session(started: SystemTime, proven: Option<SystemTime>) -> Session {
        Session {
            hash: [0; 32],
            realm: Realm::Staff,
            admin: AccountId::new(1),
            started_at: started,
            proven_at: proven,
            last_seen_at: started,
            ends_at: started + Duration::from_hours(12),
        }
    }

    fn set(saved: bool) -> CodeSet {
        CodeSet {
            made_at: SystemTime::UNIX_EPOCH,
            saved,
            unused: 10,
        }
    }

    /// A login in the last ten minutes may make any set; a session joining began may make only a first one, and
    /// only for ten minutes.
    #[test]
    fn only_a_fresh_login_or_a_new_join_may_make_codes() {
        let now = SystemTime::now();
        let ago = |minutes| now - Duration::from_mins(minutes);
        let joined = session(ago(9), None);
        let logged_in = session(ago(60), Some(ago(9)));
        let stale = session(ago(60), Some(ago(11)));
        assert!(may_make(&joined, None, now));
        assert!(may_make(&joined, Some(set(false)), now));
        assert!(!may_make(&joined, Some(set(true)), now));
        assert!(!may_make(&session(ago(11), None), None, now));
        assert!(
            !may_make(&session(ago(10), None), None, now),
            "ten minutes is too late"
        );
        assert!(may_make(&logged_in, Some(set(true)), now));
        assert!(!may_make(&stale, None, now));
        // A start this server's clock puts in the future counts as new, and the database decides.
        assert!(may_make(
            &session(now + Duration::from_secs(5), None),
            None,
            now
        ));
    }
}
