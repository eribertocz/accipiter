//! `POST /v1/query` once its caller is identified with the scope `query`: stage 1 of the
//! request, the `Idempotency-Key` header, the `Accept` header, then the request path of the
//! core and the delivery of its result (API-3.1 to API-3.3, REC-4.1).
//!
//! The order is fixed: the body is read as an `accipiter.request` only after identity
//! (REC-4.1), so a malformed body from a client without a valid token gets the identity error.
//! `Idempotency-Key` comes after stage 1, like the field `idempotency_key` it stands for
//! (API-3.2). `Accept` needs the `result_format` of the body, so it is checked after stage 1 and
//! before the query runs (API-3.3). Every rejection made here is recorded in the audit log with
//! its exact code (REC-11.1). A ticket in `Accipiter-Session` and in the body, or a repeated
//! `Accipiter-Session`, is malformed (API-2.3a).

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::stage_one::{LaterField, Rejection, RequestSizeLimit, check_request};
use accipiter_core::{Identity, QueryPath, Received};
use axum::http::{HeaderMap, HeaderName};
use axum::response::Response;
use serde_json::{Map, Value};

use crate::accept::accepts;
use crate::delivery::{Delivered, deliver};
use crate::protected::RequestBody;
use crate::responses::{document_response, internal};
use crate::sessions::{ACCIPITER_SESSION, header_ticket};

/// The header of API-3.2.
const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");

/// A query whose caller is identified and holds the scope `query`.
pub(crate) struct QueryCall<'a> {
    /// The data request path.
    pub(crate) path: &'a Arc<QueryPath>,
    /// The request as the core received it.
    pub(crate) received: &'a Received,
    /// Its caller.
    pub(crate) identity: &'a Identity,
    /// Its headers.
    pub(crate) headers: &'a HeaderMap,
    /// Its body.
    pub(crate) body: RequestBody<'a>,
}

/// The answer to `call`: the result in its format, or the problem of the first check or stage
/// that fails.
pub(crate) async fn answer(call: &QueryCall<'_>) -> Response {
    let request_id = call.received.request_id;
    let checked = call
        .path
        .read_request(call.received, || read_request(call.headers, call.body));
    let request = match checked {
        Ok(request) => request,
        Err(rejection) => {
            return refuse(call, rejection.error(request_id), rejection.additional()).await;
        }
    };
    if call.headers.contains_key(IDEMPOTENCY_KEY) {
        let field = LaterField::IdempotencyKey;
        let mut members = Map::new();
        members.insert("operation".to_owned(), Value::from("query"));
        members.insert("available_in".to_owned(), Value::from(field.available_in()));
        let error = AccipiterError::new(ErrorCode::NotYetAvailable, request_id);
        return refuse(call, error, members).await;
    }
    let format = request.result_format.unwrap_or(ResultFormat::Arrow);
    if !accepts(call.headers, format) {
        let error = AccipiterError::new(ErrorCode::ApiNotAcceptable, request_id);
        return refuse(call, error, Map::new()).await;
    }
    match call
        .path
        .query(call.received, call.identity, &request)
        .await
    {
        Ok(stream) => {
            let delivered = Delivered {
                path: Arc::clone(call.path),
                identity: call.identity.clone(),
                format,
                values_limit: None,
            };
            deliver(delivered, stream).await
        }
        Err(document) => document_response(&document),
    }
}

/// Stage 1 of a request with `headers` and `body`: a repeated `Accipiter-Session` (API-2.3a), then the body (REC-2.3), and a
/// ticket in the header and in the body (API-2.3a). A ticket in the header alone is the
/// `session` of the request (API-2.3).
pub(crate) fn read_request(
    headers: &HeaderMap,
    body: RequestBody<'_>,
) -> Result<Request, Rejection> {
    let ticket = header_ticket(headers)?;
    let RequestBody::Read(bytes) = body else {
        return Err(Rejection::TooLarge);
    };
    let checked = check_request(bytes, RequestSizeLimit::DEFAULT);
    if !headers.contains_key(ACCIPITER_SESSION) {
        return checked;
    }
    let mut request = in_two_places(bytes, checked)?;
    request.session = ticket;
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

/// The check of the body of a request that also carries `Accipiter-Session`: a member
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
        Err(Rejection::Malformed {
            location: "/session".to_owned(),
        })
    } else {
        checked
    }
}

/// The problem of `error` with the members `additional`, recorded in the audit log as the end
/// of the request (REC-11.1).
async fn refuse(
    call: &QueryCall<'_>,
    error: AccipiterError,
    additional: Map<String, Value>,
) -> Response {
    let Ok(mut document) = error.document() else {
        return internal();
    };
    document.additional.extend(additional);
    call.path
        .record_rejected(call.received, Some(call.identity), &document)
        .await;
    document_response(&document)
}
