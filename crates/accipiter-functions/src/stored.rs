//! Reading the body of what computes a result that waits in the work place: an export (JOB-5.1), a
//! set of pages (JOB-6.2a) and a batch (API-5.1). Each holds the request of a query, which is
//! checked as one (REC-2.3), with its location counted from its place in the body.

use std::num::NonZeroU64;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::stage_one::{
    Rejection, RequestSizeLimit, first_unknown, object_members, pointer,
};
use accipiter_core::{ExportFormat, RequestId};
use serde_json::{Map, Value};

use crate::body::RequestBody;
use crate::query::read_member;
use crate::ticket::{OutsideTicket, ticket_in_two_places};

/// Why a body is not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyRejection {
    /// By a check of stage 1 (REC-2.3).
    Form(Rejection),
    /// By a check of what the body asks for.
    Code(ErrorCode),
}

impl BodyRejection {
    /// The error of the rejection for the request `request_id`.
    #[must_use]
    pub fn error(&self, request_id: RequestId) -> AccipiterError {
        match self {
            Self::Form(rejection) => rejection.error(request_id),
            Self::Code(code) => AccipiterError::new(*code, request_id),
        }
    }
}

impl From<Rejection> for BodyRejection {
    fn from(rejection: Rejection) -> Self {
        Self::Form(rejection)
    }
}

/// Reads `body`, that of an export of a query whose ticket may come `outside`; `offers` says which
/// formats the installation has.
///
/// # Errors
///
/// The [`BodyRejection`] of the first check that fails: the request, then the format.
pub fn read_export(
    outside: OutsideTicket,
    body: RequestBody<'_>,
    offers: impl Fn(ExportFormat) -> bool,
) -> Result<(Request, ExportFormat), BodyRejection> {
    let outside = outside?;
    let members = members(body, &["request", "format"])?;
    let request = request(outside, &members)?;
    if request.result_format == Some(ResultFormat::Json) {
        return Err(malformed("/request/result_format").into());
    }
    let format = members.get("format").and_then(Value::as_str);
    let format = match format.ok_or_else(|| malformed("/format"))? {
        "parquet" => Some(ExportFormat::Parquet),
        "arrow" => Some(ExportFormat::Arrow),
        _ => None,
    };
    let format = format.filter(|format| offers(*format));
    let format = format.ok_or(BodyRejection::Code(ErrorCode::JobExportFormat))?;
    Ok((request, format))
}

/// Reads `body`, that of a set of pages of a query whose ticket may come `outside`, of at most
/// `most` rows each.
///
/// # Errors
///
/// The [`BodyRejection`] of the first check that fails: the request, then the rows of a page.
pub fn read_pages(
    outside: OutsideTicket,
    body: RequestBody<'_>,
    most: u64,
) -> Result<(Request, NonZeroU64), BodyRejection> {
    let outside = outside?;
    let members = members(body, &["request", "page_rows"])?;
    let request = request(outside, &members)?;
    let rows = match members.get("page_rows") {
        None => Some(most),
        Some(rows) => rows.as_u64().filter(|rows| *rows <= most),
    };
    let rows = rows.and_then(NonZeroU64::new);
    Ok((request, rows.ok_or_else(|| malformed("/page_rows"))?))
}

/// Reads `body`, that of a batch whose ticket comes `outside` or in it, and gives its requests,
/// each with that ticket; there are at most `most`.
///
/// # Errors
///
/// The [`BodyRejection`] of the first check that fails: the members of the body, the number of
/// requests, the ticket, and each request in order.
pub fn read_batch(
    outside: OutsideTicket,
    body: RequestBody<'_>,
    most: usize,
) -> Result<Vec<Request>, BodyRejection> {
    let outside = outside?;
    let members = members(body, &["session", "requests"])?;
    let in_body = members.get("session").cloned();
    let in_body = in_body.map(serde_json::from_value::<SessionTicket>);
    let in_body = in_body.transpose().map_err(|_| malformed("/session"))?;
    let requests = members.get("requests").and_then(Value::as_array);
    let requests = requests.filter(|requests| !requests.is_empty());
    let requests = requests.ok_or_else(|| malformed("/requests"))?;
    if requests.len() > most {
        return Err(BodyRejection::Code(ErrorCode::ApiBatchTooLarge));
    }
    let ticket = match (outside, in_body) {
        (Some(_), Some(_)) => return Err(ticket_in_two_places().into()),
        (outside, in_body) => outside.or(in_body),
    };
    let ticket = ticket.ok_or(BodyRejection::Code(ErrorCode::ApiBatchSessionRequired))?;
    let requests = requests.iter().enumerate().map(|(index, request)| {
        let request = of_a_batch(request);
        let request = request.map_err(|rejection| rejection.within(&format!("/requests/{index}")));
        Ok(Request {
            session: Some(ticket.clone()),
            ..request?
        })
    });
    requests.collect()
}

/// The request `value` of a batch, which has no ticket nor key of its own, and never becomes a job
/// (API-5.1).
fn of_a_batch(value: &Value) -> Result<Request, Rejection> {
    let members = value.as_object().ok_or_else(|| malformed(""))?;
    let request = read_member(None, members)?;
    if request.session.is_some() {
        Err(malformed("/session"))
    } else if request.idempotency_key.is_some() {
        Err(malformed("/idempotency_key"))
    } else if request.allow_background == Some(true) {
        Err(malformed("/allow_background"))
    } else {
        Ok(request)
    }
}

/// The members of `body`, which are all `known`.
fn members(body: RequestBody<'_>, known: &[&str]) -> Result<Map<String, Value>, Rejection> {
    let bytes = body.whole()?;
    if bytes.len() > RequestSizeLimit::DEFAULT.bytes() {
        return Err(Rejection::TooLarge);
    }
    let members = object_members(bytes).ok_or_else(|| malformed(""))?;
    match first_unknown(&members, known) {
        Some(name) => Err(malformed(&pointer(name))),
        None => Ok(members),
    }
}

/// The member `request` of `members`, with the ticket `outside`.
fn request(
    outside: Option<SessionTicket>,
    members: &Map<String, Value>,
) -> Result<Request, Rejection> {
    let request = members.get("request").and_then(Value::as_object);
    let request = request.ok_or_else(|| malformed("/request"))?;
    read_member(outside, request).map_err(|rejection| rejection.within("/request"))
}

fn malformed(location: &str) -> Rejection {
    Rejection::Malformed {
        location: location.to_owned(),
    }
}

#[cfg(test)]
mod tests;
