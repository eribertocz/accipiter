//! The discover functions once their caller is identified with their scopes: `POST /v1/values`
//! (DIS-5), `POST /v1/values/search` (DIS-9), `GET /v1/freshness` (DIS-6), `GET /v1/capabilities`
//! (DIS-7) and `POST /v1/explain` (DIS-8.1).
//!
//! The door reads the header `Accipiter-Session` and the body, and writes the answer. The core
//! does the rest: it calls the check of the door only after the limits of the caller, and
//! records each request once (DIS-1.7a, DIS-3.1c).

use std::sync::Arc;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::discover::{
    DiscoverBody, DiscoverRejection, ReadBody, ValueSearchBody, ValuesBody,
};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::{AccipiterError, unexpected_failure};
use accipiter_contracts::stage_one::{Rejection, RequestSizeLimit};
use accipiter_core::interfaces::{DatasetFreshness, DiscoverSettings, ReadAction, ValuesAsked};
use accipiter_core::{
    DiscoverChecked, DiscoverFunction, DiscoverReceived, Freshness, Identity, QueryPath, RequestId,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::accept::JSON;
use crate::delivery::{Delivered, deliver};
use crate::open_functions::OpenFunction;
use crate::protected::RequestBody;
use crate::query::read_request;
use crate::responses::{document_response, internal, with_body};
use crate::route::Route;
use crate::routes::ROUTES;
use crate::served::ServedFunction;
use crate::sessions::{ACCIPITER_SESSION, header_ticket};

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

/// How the core records and pins `function`, the one of `route` (DIS-1.7a, DIS-1.8, DIS-8.1).
pub(crate) const fn core_function(function: ServedFunction, route: Route) -> DiscoverFunction {
    match function {
        ServedFunction::Explain => DiscoverFunction::read(ReadAction::Explain),
        ServedFunction::Capabilities => DiscoverFunction::new(route.operation()).without_model(),
        _ => DiscoverFunction::new(route.operation()),
    }
}

/// The answer to `call`, or the problem of the first check or stage that fails.
pub(crate) async fn answer(call: &DiscoverCall<'_>) -> Response {
    let body = object(call.body);
    match call.function {
        ServedFunction::FieldValues => field_values(call, body.as_ref()).await,
        ServedFunction::SearchValues => search_values(call, body.as_ref()).await,
        ServedFunction::Freshness => freshness(call).await,
        ServedFunction::Capabilities => capabilities(call).await,
        ServedFunction::Explain => explain(call, body.as_ref()).await,
        _ => internal(),
    }
}

/// The JSON object of `body`, if it is one.
fn object(body: RequestBody<'_>) -> Option<Map<String, Value>> {
    serde_json::from_slice(body.bytes()).ok()
}

/// The values of a field, always in `json` (DIS-5.3a).
async fn field_values(call: &DiscoverCall<'_>, body: Option<&Map<String, Value>>) -> Response {
    let mut values_limit = None;
    let check = |settings: &DiscoverSettings| {
        let checked = read_values(call, settings)?;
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
                format: ResultFormat::Json,
                values_limit,
            };
            deliver(delivered, stream).await
        }
        Err(document) => document_response(&document),
    }
}

/// The checks of the body and of the ticket before anything is pinned (API-2.3a, DIS-3.1c).
fn read_values(
    call: &DiscoverCall<'_>,
    settings: &DiscoverSettings,
) -> Result<DiscoverChecked<ValuesAsked>, Box<ErrorDocument>> {
    let read = || {
        let (body, in_body, _) = read_body::<ValuesBody>(call.body)?;
        let limit = body.limit(settings.values_max)?;
        Ok(DiscoverChecked {
            ticket: only_ticket(call.headers, in_body)?,
            request: ValuesAsked {
                field: body.field,
                contains: body.contains,
                filter: body.filter,
                limit,
            },
        })
    };
    let request_id = call.received.request_id();
    read().map_err(|rejection: DiscoverRejection| document(rejection.error(request_id), request_id))
}

/// The values that contain a text (DIS-9.5).
async fn search_values(call: &DiscoverCall<'_>, body: Option<&Map<String, Value>>) -> Response {
    let request_id = call.received.request_id();
    let read = || {
        let (body, in_body, _) = read_body::<ValueSearchBody>(call.body)?;
        Ok(DiscoverChecked {
            ticket: only_ticket(call.headers, in_body)?,
            request: body.text,
        })
    };
    let check = || {
        read().map_err(|rejection: DiscoverRejection| {
            document(rejection.error(request_id), request_id)
        })
    };
    let answer = call
        .path
        .search_values(call.received, call.identity, body, check);
    match answer.await {
        Ok(answer) => respond(&answer),
        Err(document) => document_response(&document),
    }
}

/// Reads the body of a discover function: its size, its members and their form (DIS-3.1b).
pub(crate) fn read_body<B: DiscoverBody>(
    body: RequestBody<'_>,
) -> Result<ReadBody<B>, DiscoverRejection> {
    let RequestBody::Read(bytes) = body else {
        return Err(DiscoverRejection::Request(Rejection::TooLarge));
    };
    B::read(bytes, RequestSizeLimit::DEFAULT)
}

/// The ticket of the request: `in_body` or the one of the header `Accipiter-Session`, never both
/// (API-2.3a). It is read after the form of the body (DIS-3.1c).
pub(crate) fn only_ticket(
    headers: &HeaderMap,
    in_body: Option<SessionTicket>,
) -> Result<Option<SessionTicket>, DiscoverRejection> {
    let in_header = header_ticket(headers).map_err(DiscoverRejection::Request)?;
    if in_body.is_some() && headers.contains_key(ACCIPITER_SESSION) {
        let location = "/session".to_owned();
        let twice = Rejection::Malformed { location };
        return Err(DiscoverRejection::Request(twice));
    }
    Ok(in_body.or(in_header))
}

/// The check of a function without a body: the ticket of the header (API-2.3a).
fn read_ticket(call: &DiscoverCall<'_>) -> Result<DiscoverChecked<()>, Box<ErrorDocument>> {
    let request_id = call.received.request_id();
    let ticket = header_ticket(call.headers)
        .map_err(|rejection| rejection_document(&rejection, request_id))?;
    Ok(DiscoverChecked {
        ticket,
        request: (),
    })
}

/// The freshness of the datasets of the caller (DIS-6.1a).
async fn freshness(call: &DiscoverCall<'_>) -> Response {
    let check = || read_ticket(call);
    match call
        .path
        .freshness(call.received, call.identity, check)
        .await
    {
        Ok(freshness) => respond(&freshness_value(&freshness)),
        Err(document) => document_response(&document),
    }
}

/// The freshness as DIS-6.1a writes it.
fn freshness_value(freshness: &Freshness) -> Value {
    let publication = freshness
        .publication
        .as_ref()
        .map(|(manifest_id, published_at)| {
            json!({"manifest_id": manifest_id.as_str(), "published_at": published_at})
        });
    let datasets: Vec<Value> = freshness.datasets.iter().map(dataset_value).collect();
    json!({"publication": publication, "datasets": datasets})
}

/// The freshness of one dataset, every member present (DIS-6.1a, DIS-6.4).
fn dataset_value(dataset: &DatasetFreshness) -> Value {
    json!({
        "dataset": dataset.dataset,
        "data_as_of": dataset.data_as_of,
        "target_seconds": dataset.target_seconds,
        "age_seconds": dataset.age_seconds,
        "meets_target": dataset.meets_target,
        "status": dataset.status.text(),
    })
}

/// The capabilities of the caller (DIS-7).
async fn capabilities(call: &DiscoverCall<'_>) -> Response {
    let check = || read_ticket(call);
    let functions = functions(call.identity);
    let answer = call
        .path
        .capabilities(call.received, call.identity, functions, check);
    match answer.await {
        Ok(capabilities) => match serde_json::to_value(&capabilities) {
            Ok(value) => respond(&value),
            Err(_) => internal(),
        },
        Err(document) => document_response(&document),
    }
}

/// The `operationId` of every route of the table that this version serves and the scopes of
/// `identity` allow, those that need no scope or no token included (DIS-7.1a).
fn functions(identity: &Identity) -> Vec<&'static str> {
    let callable = |route: &&Route| match ServedFunction::of(**route) {
        Some(function) => function.permits(**route, identity),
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
    read_request(call.headers, call.body).map_err(|rejection| {
        let mut document = rejection_document(&rejection, call.received.request_id());
        if let Some(operation) = document.additional.get_mut("operation") {
            *operation = ReadAction::Explain.operation().into();
        }
        document
    })
}

/// The document of `rejection`, with its additional members.
fn rejection_document(rejection: &Rejection, request_id: RequestId) -> Box<ErrorDocument> {
    let mut document = document(rejection.error(request_id), request_id);
    document.additional.extend(rejection.additional());
    document
}

/// The document of `error`.
fn document(error: AccipiterError, request_id: RequestId) -> Box<ErrorDocument> {
    let document = error.document();
    Box::new(document.unwrap_or_else(|failure| unexpected_failure(&failure, request_id)))
}

/// The answer 200 with the JSON `content`.
fn respond(content: &impl Serialize) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
        Err(_) => internal(),
    }
}
