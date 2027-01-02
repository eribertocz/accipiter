//! The discover functions once their caller is identified with their scopes: `POST /v1/values`
//! (DIS-5), `POST /v1/values/search` (DIS-9), `GET /v1/freshness` (DIS-6), `GET /v1/capabilities`
//! (DIS-7) and `POST /v1/explain` (DIS-8.1).
//!
//! The door reads the header `Accipiter-Session` and the body, and writes the answer. The core
//! does the rest: it calls the check of the door only after the limits of the caller, and
//! records each request once (DIS-1.7a, DIS-3.1c).

use std::sync::Arc;

use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_core::interfaces::{DiscoverSettings, ReadAction};
use accipiter_core::{
    Collected, DiscoverFunction, DiscoverReceived, Identity, OfferedFunctions, QueryPath,
};
use accipiter_functions::freshness::freshness_value;
use accipiter_functions::query::read_request;
use accipiter_functions::values::{read_value_search, read_values};
use accipiter_functions::{RequestBody, read_ticket, rejection_document};
use accipiter_http::responses::{document_response, internal, with_body};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::accept::JSON;
use crate::delivery::{Delivered, deliver};
use crate::open_functions::OpenFunction;
use crate::route::Route;
use crate::routes::ROUTES;
use crate::served::ServedFunction;
use crate::sessions::header_ticket;

/// A discover function whose caller is identified and holds its scopes.
pub(crate) struct DiscoverCall<'a> {
    /// The data request path.
    pub(crate) path: &'a Arc<QueryPath>,
    /// The request as the core received it.
    pub(crate) received: &'a DiscoverReceived,
    /// Its caller.
    pub(crate) identity: &'a Identity,
    /// The function of its route.
    pub(crate) function: ServedFunction,
    /// Its headers.
    pub(crate) headers: &'a HeaderMap,
    /// Its body.
    pub(crate) body: RequestBody<'a>,
}

/// How the core limits, records and pins `function`, the one of `route` (DIS-1.7a, DIS-1.8,
/// DIS-8.1, LIM-4.4).
pub(crate) const fn core_function(function: ServedFunction, route: Route) -> DiscoverFunction {
    match function {
        ServedFunction::Explain => DiscoverFunction::read(ReadAction::Explain),
        ServedFunction::Capabilities => DiscoverFunction::new(route.operation())
            .without_model()
            .without_quota(),
        _ => DiscoverFunction::new(route.operation()),
    }
}

/// The answer to `call`, or the problem of the first check or stage that fails.
pub(crate) async fn answer(call: &DiscoverCall<'_>) -> Response {
    let body = call.body.object();
    match call.function {
        ServedFunction::FieldValues => field_values(call, body.as_ref()).await,
        ServedFunction::SearchValues => search_values(call, body.as_ref()).await,
        ServedFunction::Freshness => freshness(call).await,
        ServedFunction::Capabilities => capabilities(call).await,
        ServedFunction::Explain => explain(call, body.as_ref()).await,
        _ => internal(),
    }
}

/// The values of a field, always in `json` (DIS-5.3a).
async fn field_values(call: &DiscoverCall<'_>, body: Option<&Map<String, Value>>) -> Response {
    let mut values_limit = None;
    let check = |settings: &DiscoverSettings| {
        let ticket = header_ticket(call.headers);
        let request_id = call.received.request_id();
        let checked = read_values(call.body, ticket, settings, request_id)?;
        values_limit = Some(checked.request.limit);
        Ok(checked)
    };
    let started = call
        .path
        .field_values(call.received, call.identity, body, check);
    match started.await {
        Ok(stream) => {
            let delivered = Delivered {
                path: Arc::clone(call.path),
                identity: call.identity.clone(),
                delivers: Collected::Result(ResultFormat::Json),
                values_limit,
                // A `json` result is whole before it leaves.
                held_bytes: 0,
            };
            deliver(delivered, stream).await
        }
        Err(document) => document_response(&document),
    }
}

/// The values that contain a text (DIS-9.5).
async fn search_values(call: &DiscoverCall<'_>, body: Option<&Map<String, Value>>) -> Response {
    let answer = call
        .path
        .search_values(call.received, call.identity, body, |searches| {
            read_value_search(call.body, header_ticket(call.headers), searches)
        });
    match answer.await {
        Ok(answer) => respond(&answer),
        Err(document) => document_response(&document),
    }
}

/// The freshness of the datasets of the caller (DIS-6.1a).
async fn freshness(call: &DiscoverCall<'_>) -> Response {
    let ticket = header_ticket(call.headers);
    let check = || read_ticket(ticket, call.received.request_id());
    match call
        .path
        .freshness(call.received, call.identity, check)
        .await
    {
        Ok(freshness) => respond(&freshness_value(&freshness)),
        Err(document) => document_response(&document),
    }
}

/// The capabilities of the caller (DIS-7).
async fn capabilities(call: &DiscoverCall<'_>) -> Response {
    let ticket = header_ticket(call.headers);
    let check = || read_ticket(ticket, call.received.request_id());
    let offered = OfferedFunctions {
        functions: functions(call.identity, call.path.offers_jobs()),
        result_formats: vec![ResultFormat::Arrow, ResultFormat::Json],
    };
    let answer = call
        .path
        .capabilities(call.received, call.identity, offered, check);
    match answer.await {
        Ok(capabilities) => match serde_json::to_value(&capabilities) {
            Ok(value) => respond(&value),
            Err(_) => internal(),
        },
        Err(document) => document_response(&document),
    }
}

/// The `operationId` of every route of the table that this version serves and the scopes of
/// `identity` allow, those that need no scope or no token included (DIS-7.1a), and those of the jobs
/// only with `jobs` (JOB-1.6).
fn functions(identity: &Identity, jobs: bool) -> Vec<&'static str> {
    let callable = |route: &&Route| match ServedFunction::of(**route) {
        Some(function) => (jobs || !function.is_job()) && function.permits(**route, identity),
        None => OpenFunction::of(**route).is_some(),
    };
    ROUTES
        .iter()
        .filter(callable)
        .map(|route| route.operation())
        .collect()
}

/// The explanation of the compiler, without change (DIS-8.1a).
async fn explain(call: &DiscoverCall<'_>, body: Option<&Map<String, Value>>) -> Response {
    let check = || read_explained(call);
    let answer = call.path.explain(call.received, call.identity, body, check);
    match answer.await {
        Ok(explanation) => with_body(StatusCode::OK, JSON, explanation.into_bytes()),
        Err(document) => document_response(&document),
    }
}

/// The request to explain, checked as a query is (REC-2.3); a field of a later version names
/// this operation (API-2.11).
fn read_explained(call: &DiscoverCall<'_>) -> Result<Request, Box<ErrorDocument>> {
    read_request(header_ticket(call.headers), call.body).map_err(|rejection| {
        let mut document = rejection_document(&rejection, call.received.request_id());
        if let Some(operation) = document.additional.get_mut("operation") {
            *operation = ReadAction::Explain.operation().into();
        }
        document
    })
}

/// The answer 200 with the JSON `content`.
fn respond(content: &impl Serialize) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
        Err(_) => internal(),
    }
}
