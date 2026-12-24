//! The session routes once their caller is identified with the scope `query` or `discover`:
//! `POST /v1/sessions`, `GET` and `DELETE /v1/sessions/current`,
//! `GET /v1/sessions/current/news`, `POST /v1/sessions/current/renew` (SES-3 to SES-5,
//! SES-7.2) and `GET /v1/sessions/current/summary`, the signed summary of a session (RCP-6.8a).
//!
//! The door reads the body (SES-3.10, SES-5.4) and the header `Accipiter-Session`, which the
//! routes under `/v1/sessions/current` read the ticket from (SES-5.7, API-2.3); the core answers
//! and records. A repeated header is malformed at `""` (API-2.3a). Every rejection made here is
//! recorded with its exact code (AUD-2.2, AUD-2.5).

use accipiter_contracts::SessionTicket;
use accipiter_contracts::documents::session::{OpenSessionBody, RenewSessionBody};
use accipiter_contracts::stage_one::{Rejection, RequestSizeLimit};
use accipiter_core::interfaces::{SessionNews, SessionOperation, SessionReply};
use accipiter_core::{Identity, QueryPath, SessionReceived};
use axum::http::{HeaderMap, HeaderName, StatusCode};
use axum::response::Response;
use serde_json::{Value, json};

use crate::protected::RequestBody;
use crate::responses::{bare, document_response, internal, with_body};
use crate::served::ServedFunction;

/// The header of the session ticket (API-2.3).
pub(crate) const ACCIPITER_SESSION: HeaderName = HeaderName::from_static("accipiter-session");

/// The media type of every answer with a body but the summary.
const JSON: &str = "application/json";

/// The media type of the summary, a compact JWS (RFC 7515, section 9.2.1).
const JOSE: &str = "application/jose";

/// The ticket of `Accipiter-Session`: none without the header, the ticket of one header, and a
/// malformed request for a repeated header (API-2.3a). A header that is there and is empty or is
/// not text is a ticket that is not valid, never no ticket.
pub(crate) fn header_ticket(headers: &HeaderMap) -> Result<Option<SessionTicket>, Rejection> {
    let mut values = headers.get_all(ACCIPITER_SESSION).iter();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(Rejection::Malformed {
            location: String::new(),
        });
    }
    let text = first.to_str().unwrap_or_default().to_owned();
    let ticket = SessionTicket::try_from(text).unwrap_or_else(|_| SessionTicket::unreadable());
    Ok(Some(ticket))
}

/// The rejection of a request with a ticket in `Accipiter-Session` and in its body, equal or not
/// (API-2.3a).
pub(crate) fn ticket_in_two_places() -> Rejection {
    Rejection::Malformed {
        location: "/session".to_owned(),
    }
}

/// A session route whose caller is identified and holds its scope.
pub(crate) struct SessionCall<'a> {
    /// The data request path.
    pub(crate) path: &'a QueryPath,
    /// The request as the core received it.
    pub(crate) received: &'a SessionReceived,
    /// Its caller.
    pub(crate) identity: &'a Identity,
    /// The function of its route.
    pub(crate) function: ServedFunction,
    /// Its headers.
    pub(crate) headers: &'a HeaderMap,
    /// Its body.
    pub(crate) body: RequestBody<'a>,
}

/// The answer to `call`: the session, its news or 204, or the problem of the first check that
/// fails. The body is read first, then the header, and the ticket is checked after both
/// (SES-5.7).
pub(crate) async fn answer(call: &SessionCall<'_>) -> Response {
    let read = call.path.read_request(&call.received.received, || {
        let operation = operation(call.function, call.body)?;
        let ticket = header_ticket(call.headers)?;
        Ok((operation, ticket))
    });
    let (operation, ticket) = match read {
        Ok(read) => read,
        Err(rejection) => return refuse(call, &rejection).await,
    };
    let ticket = if operation.reads_ticket() {
        ticket
    } else {
        None
    };
    let reply = call
        .path
        .session(call.received, call.identity, &operation, ticket.as_ref())
        .await;
    match reply {
        Ok(SessionReply::Session(session)) => match serde_json::to_value(&*session) {
            Ok(value) => respond(&value),
            Err(_) => internal(),
        },
        Ok(SessionReply::News(news)) => respond(&news_value(&news)),
        Ok(SessionReply::Closed) => bare(StatusCode::NO_CONTENT),
        Ok(SessionReply::Summary(summary)) => {
            with_body(StatusCode::OK, JOSE, summary.as_str().as_bytes().to_vec())
        }
        Ok(SessionReply::SummaryAccepted) => internal(),
        Err(document) => document_response(&document),
    }
}

/// The function of `function` with what its body carries (SES-3.10, SES-5.4); describe, news,
/// close and the summary take no body.
fn operation(
    function: ServedFunction,
    body: RequestBody<'_>,
) -> Result<SessionOperation, Rejection> {
    let RequestBody::Read(bytes) = body else {
        return Err(Rejection::TooLarge);
    };
    let limit = RequestSizeLimit::DEFAULT;
    Ok(match function {
        ServedFunction::OpenSession => SessionOperation::Open(OpenSessionBody::read(bytes, limit)?),
        ServedFunction::RenewSession => {
            SessionOperation::Renew(RenewSessionBody::read(bytes, limit)?)
        }
        ServedFunction::SessionNews => SessionOperation::News,
        ServedFunction::CloseSession => SessionOperation::Close,
        ServedFunction::SessionSummary => SessionOperation::Summary,
        _ => SessionOperation::Describe,
    })
}

/// The news as SES-5.2 writes them.
fn news_value(news: &SessionNews) -> Value {
    json!({
        "session_id": news.session_id.as_str(),
        "changed": news.changed,
        "usable": news.usable,
    })
}

/// The answer 200 with the JSON `content`.
fn respond(content: &Value) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
        Err(_) => internal(),
    }
}

/// The problem of `rejection`, recorded in the audit log as the end of the request (AUD-2.2).
async fn refuse(call: &SessionCall<'_>, rejection: &Rejection) -> Response {
    let request_id = call.received.request_id();
    let error = rejection.error(request_id);
    let Ok(mut document) = error.document() else {
        return internal();
    };
    document.additional.extend(rejection.additional());
    call.path
        .record_session_rejected(call.received, Some(call.identity), &document)
        .await;
    document_response(&document)
}
