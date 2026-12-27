//! The session ticket of a request, which comes outside its body or in it, never in both
//! (API-2.3a).

use accipiter_contracts::SessionTicket;
use accipiter_contracts::discover::DiscoverRejection;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::stage_one::Rejection;
use accipiter_core::{DiscoverChecked, RequestId};

use crate::rejection::rejection_document;

/// The ticket that came outside the body of a request, if one did, or why it cannot be read. A
/// function answers that rejection in its place among its checks.
pub type OutsideTicket = Result<Option<SessionTicket>, Rejection>;

/// The rejection of a request with a ticket outside its body and in it, equal or not (API-2.3a).
pub(crate) fn ticket_in_two_places() -> Rejection {
    Rejection::Malformed {
        location: "/session".to_owned(),
    }
}

/// The ticket of the request: `in_body` or `outside`, never both (API-2.3a). It is read after the
/// form of the body (DIS-3.1c).
pub(crate) fn only_ticket(
    outside: OutsideTicket,
    in_body: Option<SessionTicket>,
) -> Result<Option<SessionTicket>, DiscoverRejection> {
    let outside = outside.map_err(DiscoverRejection::Request)?;
    if in_body.is_some() && outside.is_some() {
        return Err(DiscoverRejection::Request(ticket_in_two_places()));
    }
    Ok(in_body.or(outside))
}

/// The check of a discover function without a body, of the request `request_id`: its ticket
/// (API-2.3a).
///
/// # Errors
///
/// The document of a ticket that cannot be read.
pub fn read_ticket(
    outside: OutsideTicket,
    request_id: RequestId,
) -> Result<DiscoverChecked<()>, Box<ErrorDocument>> {
    let ticket = outside.map_err(|rejection| rejection_document(&rejection, request_id))?;
    Ok(DiscoverChecked {
        ticket,
        request: (),
    })
}
