//! Reading a query: stage 1 of its request (REC-2.3), with the ticket that came outside its body.

use accipiter_contracts::documents::request::Request;
use accipiter_contracts::stage_one::{Rejection, RequestSizeLimit, check_request};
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
    if outside.is_none() {
        return checked;
    }
    let mut request = in_two_places(bytes, checked)?;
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

/// The check of the body of a request that also has a ticket outside it: a member
/// `session`, equal or not, fails as a failure of the form of `session` (REC-2.3 step 5), unless
/// an earlier check already failed (API-2.3a).
fn in_two_places(bytes: &[u8], checked: Result<Request, Rejection>) -> Result<Request, Rejection> {
    let has_session = serde_json::from_slice::<Map<String, Value>>(bytes)
        .is_ok_and(|members| members.contains_key("session"));
    if !has_session {
        return checked;
    }
    let later = match &checked {
        Ok(_) | Err(Rejection::QueryOrSql | Rejection::NotYetAvailable(_)) => true,
        Err(Rejection::Malformed { location }) => AFTER_SESSION.contains(&location.as_str()),
        Err(Rejection::TooLarge) => false,
    };
    if later {
        Err(ticket_in_two_places())
    } else {
        checked
    }
}
