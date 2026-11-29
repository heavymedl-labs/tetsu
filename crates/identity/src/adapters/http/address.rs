//! A staff member's notification address page (ADR-0041, ADR-0099), at `/settings/notification-address` on the staff
//! host: the address notices also reach, if any, and forms to set one by a code emailed to it, and to remove it. Asking
//! for a code and removing an address need a passkey login in the last ten minutes, as the database decides; otherwise
//! the page asks the person to log in again. Each form returns to the page with one word, such as `?said=sent`, that
//! the page turns into a fixed sentence.

use super::{
    HeaderMap, IntoResponse, Posted, REALM, Response, Served, Shared, Shell, State, Template, Uri,
    browser, fresh, page, query, see_other, seen, typed, unavailable_page,
};
use crate::domain::{AddressCode, AddressConfirmed, AddressRemoved, Session};
use crate::mail::address_code_message;
use crate::ports::StaffStore;
use crate::use_cases::AskedAddress;
use axum::routing::get;
use std::sync::Arc;
use std::time::SystemTime;
use tetsu_kernel::Address;

/// The address page, where asking for a code posts too.
pub(super) const ADDRESS: &str = "/settings/notification-address";
/// Where typing a code posts.
pub(super) const CONFIRM: &str = "/settings/notification-address/confirm";
/// Where removing the address posts.
pub(super) const REMOVE: &str = "/settings/notification-address/remove";

/// The address page's routes, which staff's merge.
pub(super) fn routes<S: StaffStore + Send + Sync + 'static>() -> axum::Router<Arc<Served<S>>> {
    axum::Router::new()
        .route(
            ADDRESS,
            get(address_page::<S>).merge(super::form_route::<S, _>(Step::Ask)),
        )
        .route(CONFIRM, super::form_route::<S, _>(Step::Confirm))
        .route(REMOVE, super::form_route::<S, _>(Step::Remove))
}

/// A staff member's notification address, for their Security page's row (ADR-0099).
pub(super) fn current<'a, S: StaffStore + Send + Sync>(
    served: &'a Served<S>,
    session: &'a Session,
) -> super::Addressed<'a> {
    Box::pin(async move {
        let address = served.admins.notification_address(session).await?;
        Ok(Some(address.email))
    })
}

#[derive(Template)]
#[template(path = "account_notification_address.html")]
struct AddressPage {
    shell: Shell,
    /// The confirmed address, if any.
    email: Option<String>,
    /// The address a code is out for to this session, if any.
    pending: Option<String>,
    /// Whether the session proved a passkey in the last ten minutes, so may ask for a code or remove the address.
    fresh: bool,
    /// What the last form came to, as a sentence; none on a plain visit.
    said: Option<&'static str>,
    /// Whether the last form named no address, or a wrong code, so its field points to the sentence.
    invalid_email: bool,
    wrong_code: bool,
    /// Where logging in again posts: logging out, then back here.
    again: String,
}

through_shell!(AddressPage);

/// What each word a form returns with says on the page.
const SAID: [(&str, &str); 12] = [
    (
        "sent",
        "We emailed a code to that address. Type it below within 10 minutes.",
    ),
    (
        "unsent",
        "The code could not be emailed just now. Try again in a minute.",
    ),
    ("invalid", "That doesn't look like an email address."),
    ("same", "That address already gets your notices."),
    ("limited", "Five codes went out this hour. Try again later."),
    ("stale", "Log in again to change where notices go."),
    (
        "wrong",
        "That code isn't right. After five wrong codes, ask for a new one.",
    ),
    ("spent", "That code has run out. Ask for a new one."),
    ("confirmed", "Notices now reach this address too."),
    ("removed", "Notices no longer reach a second address."),
    ("absent", "Notices already reach only your account's email."),
    (
        "withheld",
        "Tetsu can't email that address yet, so no code was sent.",
    ),
];

/// The address page. A staff member with no saved recovery codes is sent to save them first.
async fn address_page<S: StaffStore>(
    State(served): Shared<S>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let web = &served.web;
    let (session, _, person) = match seen(
        &served,
        &headers,
        ADDRESS,
        "could not show a person's address",
    )
    .await
    {
        Ok(viewer) => viewer,
        Err(refused) => return refused.into_response(),
    };
    let address = match served.admins.notification_address(&session).await {
        Ok(address) => address,
        Err(error) => {
            return unavailable_page(web, &headers, "could not show a person's address", &error);
        }
    };
    let word = query(&uri, "said");
    page(&AddressPage {
        email: address.email,
        pending: address.pending,
        fresh: fresh(session.proven_at(), SystemTime::now()),
        said: word.and_then(|word| super::said_in(&SAID, word)),
        invalid_email: word == Some("invalid"),
        wrong_code: word == Some("wrong"),
        again: format!("{}?next={ADDRESS}", REALM.logout),
        shell: Shell::of::<S>(web, &headers, person, ADDRESS),
    })
}

/// A form the address page posts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Ask,
    Confirm,
    Remove,
}

impl Step {
    /// The route the form posts to, as a refused request's record names it.
    const fn route(self) -> &'static str {
        match self {
            Self::Ask => ADDRESS,
            Self::Confirm => CONFIRM,
            Self::Remove => REMOVE,
        }
    }
}

impl<S: StaffStore + Send + Sync + 'static> super::FormStep<S> for Step {
    /// Checked as every change is, and sent to save recovery codes first by one who has none.
    fn at(self) -> super::FormRoute<'static> {
        super::FormRoute {
            route: self.route(),
            back: ADDRESS,
            what: "could not change a person's address",
            gated: true,
        }
    }

    /// Each returns to the page saying what it came to.
    fn answer<'a>(
        self,
        served: &'a Served<S>,
        form: &'a Posted<'a>,
        session: &'a Session,
    ) -> super::Answering<'a> {
        Box::pin(async move {
            let actor = browser(S::REALM, form.headers, Some(session.admin()));
            let said = match self {
                Self::Ask => ask(served, form.body, session, &actor).await,
                Self::Confirm => confirm(served, form.body, session, &actor).await,
                Self::Remove => {
                    served
                        .admins
                        .remove_address(session, &actor)
                        .await
                        .map(|removed| match removed {
                            AddressRemoved::Removed => "removed",
                            AddressRemoved::Stale => "stale",
                            AddressRemoved::Absent => "absent",
                        })
                }
            };
            match said {
                Ok(said) => see_other(&format!("{ADDRESS}?said={said}")),
                Err(error) => unavailable_page(
                    &served.web,
                    form.headers,
                    "could not change a person's address",
                    &error,
                ),
            }
        })
    }
}

/// Asks for a code to the address the form names, and emails it when one went out.
async fn ask<S: StaffStore>(
    served: &Served<S>,
    body: &[u8],
    session: &Session,
    actor: &crate::domain::Actor,
) -> Result<&'static str, crate::domain::Error> {
    let Some(email) = typed(body, "email").and_then(|email| Address::parse(email.trim())) else {
        return Ok("invalid");
    };
    let (code, key) = match served.admins.ask_address(session, &email, actor).await? {
        AskedAddress::Sent(code, key) => (code, key),
        AskedAddress::Stale => return Ok("stale"),
        AskedAddress::Same => return Ok("same"),
        AskedAddress::Limited(_) => return Ok("limited"),
    };
    // A code that did not go, withheld or failed, is taken back, so the page offers no field for it; it still counts
    // against the hour, as a failed send may have arrived. A withheld one says the address cannot get mail from Tetsu
    // yet, as before #151.
    let message = address_code_message(email, &code, key);
    let said = super::posted(&served.web, message, "withheld").await;
    if said != "sent" {
        served.admins.withdraw_code(session, &code, actor).await?;
    }
    Ok(said)
}

/// Confirms the address a code is out for by the code the form names; one that is not six digits is wrong, and
/// counts no try.
async fn confirm<S: StaffStore>(
    served: &Served<S>,
    body: &[u8],
    session: &Session,
    actor: &crate::domain::Actor,
) -> Result<&'static str, crate::domain::Error> {
    let Some(code) = typed(body, "code").and_then(|code| AddressCode::parse(&code)) else {
        return Ok("wrong");
    };
    let confirmed = served.admins.confirm_address(session, &code, actor).await?;
    Ok(match confirmed {
        AddressConfirmed::Confirmed { .. } => "confirmed",
        AddressConfirmed::Wrong => "wrong",
        AddressConfirmed::Spent => "spent",
    })
}
