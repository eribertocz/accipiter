//! Reading a query: stage 1 of its request (REC-2.3), with the ticket that came outside its body.

use accipiter_contracts::SessionTicket;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::stage_one::{
    Rejection, RequestSizeLimit, check_request, check_request_members, object_members,
};
use serde_json::{Map, Value};

use crate::body::RequestBody;
use crate::ticket::{OutsideTicket, ticket_in_two_places};

/// Stage 1 of a request with the ticket `outside` and `body`: a ticket that cannot be read
/// (API-2.3a), then the body (REC-2.3), and a ticket outside the body and in it (API-2.3a). A
/// ticket outside alone is the `session` of the request (API-2.3).
///
/// # Errors
///
/// The [`Rejection`] of the first check that fails.
pub fn read_request(outside: OutsideTicket, body: RequestBody<'_>) -> Result<Request, Rejection> {
    let outside = outside?;
    let bytes = body.whole()?;
    let checked = check_request(bytes, RequestSizeLimit::DEFAULT);
    let in_body = || object_members(bytes).is_some_and(|it| it.contains_key("session"));
    with_ticket(outside, checked, in_body)
}

/// Stage 1 of a request with the ticket `outside` that is the object `members` of a body already
/// read.
pub(crate) fn read_member(
    outside: Option<SessionTicket>,
    members: &Map<String, Value>,
) -> Result<Request, Rejection> {
    let checked = check_request_members(members);
    with_ticket(outside, checked, || members.contains_key("session"))
}

/// The request `checked` with the ticket `outside`, if there is one, and only if it `has_session`
/// not.
fn with_ticket(
    outside: Option<SessionTicket>,
    checked: Result<Request, Rejection>,
    has_session: impl FnOnce() -> bool,
) -> Result<Request, Rejection> {
    if outside.is_none() {
        return checked;
    }
    let mut request = if has_session() {
        in_two_places(checked)?
    } else {
        checked?
    };
    request.session = outside;
    Ok(request)
}

/// The members of REC-2.3 step 5 after `session`, in their order, and the checks that follow
/// step 5: a failure of one of them comes after a failure of the form of `session`.
const AFTER_SESSION: [&str; 4] = [
    "/session",
    "/result_format",
    "/idempotency_key",
    "/allow_background",
];

/// The check of a request that has a ticket outside it and a member `session`: the member, equal
/// or not, fails as a failure of the form of `session` (REC-2.3 step 5), unless
/// an earlier check already failed (API-2.3a).
fn in_two_places(checked: Result<Request, Rejection>) -> Result<Request, Rejection> {
    let later = match &checked {
        Ok(_) | Err(Rejection::QueryOrSql { .. }) => true,
        Err(Rejection::Malformed { location }) => AFTER_SESSION.contains(&location.as_str()),
        Err(Rejection::TooLarge) => false,
    };
    if later {
        Err(ticket_in_two_places())
    } else {
        checked
    }
}
