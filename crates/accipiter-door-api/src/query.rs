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
use accipiter_core::{Collected, Identity, QueryPath, Received};
use accipiter_functions::query::read_request;
use accipiter_functions::stored::BodyRejection;
use accipiter_functions::{OutsideTicket, RequestBody};
use accipiter_http::accept::accepts;
use accipiter_http::responses::{document_response, internal};
use axum::http::HeaderMap;
use axum::response::Response;

use crate::accept::media_type;
use crate::delivery::{Delivered, deliver};
use crate::idempotency::take_key;
use crate::sessions::header_ticket;

/// A query, or a request about a job, whose caller is identified and holds its scopes.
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
    /// The bytes of an `arrow` result held before the first one leaves (API-3.5).
    pub(crate) held_bytes: usize,
}

impl QueryCall<'_> {
    /// Stage 1 of the request, and its `Idempotency-Key` header (REC-2.3, API-3.2).
    pub(crate) fn read(&self) -> Result<Request, AccipiterError> {
        let request_id = self.received.request_id;
        self.path.read_request(self.received, || {
            let read = read_request(header_ticket(self.headers), self.body);
            let mut request = read.map_err(|rejection| rejection.error(request_id))?;
            take_key(self.headers, ("", &mut request), request_id)?;
            Ok(request)
        })
    }

    /// Stage 1 of a body that holds a request and something else, read with `read`, and the
    /// `Idempotency-Key` header of that request (JOB-5.1, JOB-6.2a).
    pub(crate) fn read_with<T>(
        &self,
        read: impl FnOnce(OutsideTicket, RequestBody<'_>) -> Result<(Request, T), BodyRejection>,
    ) -> Result<(Request, T), AccipiterError> {
        let request_id = self.received.request_id;
        self.path.read_request(self.received, || {
            let read = read(header_ticket(self.headers), self.body);
            let (mut request, with) = read.map_err(|rejection| rejection.error(request_id))?;
            take_key(self.headers, ("/request", &mut request), request_id)?;
            Ok((request, with))
        })
    }

    /// The problem of `error`, recorded in the audit log as the end of the request (REC-11.1).
    pub(crate) async fn refuse(&self, error: AccipiterError) -> Response {
        let Ok(document) = error.document() else {
            return internal();
        };
        self.path
            .record_rejected(self.received, Some(self.identity), &document)
            .await;
        document_response(&document)
    }
}

/// The answer to `call`: the result in its format, or the problem of the first check or stage
/// that fails.
pub(crate) async fn answer(call: &QueryCall<'_>) -> Response {
    let request = match call.read() {
        Ok(request) => request,
        Err(error) => return call.refuse(error).await,
    };
    let format = request.result_format.unwrap_or(ResultFormat::Arrow);
    if !accepts(call.headers, media_type(format)) {
        let code = ErrorCode::ApiNotAcceptable;
        let error = AccipiterError::new(code, call.received.request_id);
        return call.refuse(error).await;
    }
    match call
        .path
        .query(call.received, call.identity, &request)
        .await
    {
        Ok(stream) => {
            let delivered = Delivered::of(call, Collected::Result(format));
            deliver(delivered, stream).await
        }
        Err(document) => document_response(&document),
    }
}
