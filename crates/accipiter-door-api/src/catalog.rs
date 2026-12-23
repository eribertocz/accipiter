//! The functions over the catalog of a user, once their caller is identified with the scope
//! `discover`: `GET /v1/catalog`, `POST /v1/catalog/element`, `POST /v1/catalog/search`,
//! `POST /v1/catalog/combinable` and `GET /v1/catalog/changes` (DIS-2, DIS-3, DIS-4, DIS-8.2).
//!
//! The door reads the form of the request and the core answers and records. What the door finds
//! wrong goes to the core too, which answers it in its place among the checks (DIS-3.1c). The
//! answers that depend on the language say so in `Content-Language` and `Vary` (API-7.2,
//! DIS-10.2a), and the catalog carries its version as `ETag` (API-7.1).

mod parameters;

use accipiter_contracts::discover::{DiscoverBody, DiscoverRejection, SearchBody};
use accipiter_contracts::stage_one::{Rejection, RequestSizeLimit};
use accipiter_contracts::{CatalogVersion, NonEmptyText};
use accipiter_core::{
    CatalogAsked, CatalogOperation, CatalogPage, CatalogReply, DiscoverReceived, Identity,
    KnownVersions, QueryPath,
};
use axum::http::header::{ACCEPT_LANGUAGE, CONTENT_LANGUAGE, ETAG, IF_NONE_MATCH, VARY};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use serde::Serialize;

use crate::protected::RequestBody;
use crate::responses::{bare, document_response, internal, with_body};
use crate::served::ServedFunction;
use crate::sessions::{ACCIPITER_SESSION, header_ticket};

/// The media type of every answer with a body.
const JSON: &str = "application/json";

/// A function over the catalog whose caller is identified and holds its scope.
pub(crate) struct CatalogCall<'a> {
    /// The data request path.
    pub(crate) path: &'a QueryPath,
    /// The request as the core received it.
    pub(crate) received: &'a DiscoverReceived,
    /// Its caller.
    pub(crate) identity: &'a Identity,
    /// The function of its route.
    pub(crate) function: ServedFunction,
    /// Its headers.
    pub(crate) headers: &'a HeaderMap,
    /// Its query string.
    pub(crate) query: Option<&'a str>,
    /// Its body.
    pub(crate) body: RequestBody<'a>,
}

/// The answer to `call`: what the function answers, 304 for a catalog the client already has,
/// or the problem of the first check that fails.
pub(crate) async fn answer(call: &CatalogCall<'_>) -> Response {
    if call.function == ServedFunction::SearchCatalog {
        return search(call).await;
    }
    let asked = asked(call);
    match call
        .path
        .catalog(call.received, call.identity, &asked)
        .await
    {
        Ok(reply) => respond(&reply),
        Err(document) => document_response(&document),
    }
}

/// The answer to a search (DIS-4.5a), likewise.
async fn search(call: &CatalogCall<'_>) -> Response {
    let asked = with_ticket::<SearchBody, _>(call, |body| body);
    let answer = call
        .path
        .search_catalog(call.received, call.identity, &asked)
        .await;
    match answer {
        Ok(answer) => in_language(ok(&answer), &answer.language),
        Err(document) => document_response(&document),
    }
}

/// What `call` asks: its parameters or its body first, then its session (DIS-3.1c). The news
/// read no session: they compare the active model (DIS-8.3a).
fn asked(call: &CatalogCall<'_>) -> Result<CatalogAsked, DiscoverRejection> {
    let asked = CatalogAsked {
        operation: CatalogOperation::Changes,
        ticket: None,
        languages: languages(call.headers),
        body: None,
    };
    match call.function {
        ServedFunction::Catalog => {
            let known = known_versions(call.headers);
            let page = parameters::page(call.query, known)?;
            Ok(CatalogAsked {
                operation: CatalogOperation::Page(page),
                ticket: header_ticket(call.headers).map_err(DiscoverRejection::Request)?,
                ..asked
            })
        }
        ServedFunction::CatalogElement => with_ticket(call, CatalogOperation::Element),
        ServedFunction::Combinable => with_ticket(call, CatalogOperation::Combinable),
        _ => Ok(asked),
    }
}

/// What the body of `call` asks, made an `operation`, with the ticket of the body
/// or of `Accipiter-Session`, never of both (API-2.3a).
fn with_ticket<B: DiscoverBody, O>(
    call: &CatalogCall<'_>,
    operation: fn(B) -> O,
) -> Result<CatalogAsked<O>, DiscoverRejection> {
    let RequestBody::Read(bytes) = call.body else {
        return Err(DiscoverRejection::Request(Rejection::TooLarge));
    };
    let (body, in_body, members) = B::read(bytes, RequestSizeLimit::DEFAULT)?;
    let in_header = header_ticket(call.headers).map_err(DiscoverRejection::Request)?;
    if in_body.is_some() && call.headers.contains_key(ACCIPITER_SESSION) {
        let location = "/session".to_owned();
        let twice = Rejection::Malformed { location };
        return Err(DiscoverRejection::Request(twice));
    }
    Ok(CatalogAsked {
        operation: operation(body),
        ticket: in_body.or(in_header),
        languages: languages(call.headers),
        body: Some(members),
    })
}

/// The values of every `name` of `headers` as one list (RFC 9110, section 5.3); `None` without
/// the header, or when one is not text.
fn list(headers: &HeaderMap, name: &HeaderName) -> Option<String> {
    let values = headers.get_all(name).iter().map(HeaderValue::to_str);
    let values: Vec<&str> = values.collect::<Result<_, _>>().ok()?;
    (!values.is_empty()).then(|| values.join(", "))
}

/// The languages of the user (DIS-10.2).
fn languages(headers: &HeaderMap) -> Option<String> {
    list(headers, &ACCEPT_LANGUAGE)
}

/// The versions of `If-None-Match`, which the weak comparison reads without their mark
/// (RFC 9110, section 13.1.2). A value that is not an entity tag matches nothing.
fn known_versions(headers: &HeaderMap) -> KnownVersions {
    let list = list(headers, &IF_NONE_MATCH).unwrap_or_default();
    if list.trim() == "*" {
        return KnownVersions::Any;
    }
    let tag = |entry: &str| {
        let entry = entry.trim();
        let strong = entry.strip_prefix("W/").unwrap_or(entry);
        let opaque = strong.strip_prefix('"')?.strip_suffix('"')?;
        Some(opaque.to_owned())
    };
    KnownVersions::These(list.split(',').filter_map(tag).collect())
}

/// The response that carries `reply`.
fn respond(reply: &CatalogReply) -> Response {
    match reply {
        CatalogReply::Page(CatalogPage::Page(page)) => {
            let response = in_language(ok(page), &page.language);
            tagged(response, &page.catalog_version)
        }
        CatalogReply::Page(CatalogPage::NotModified {
            catalog_version,
            language,
        }) => {
            let response = in_language(bare(StatusCode::NOT_MODIFIED), language);
            tagged(response, catalog_version)
        }
        CatalogReply::Element(answer) => in_language(ok(answer), &answer.language),
        CatalogReply::Combinable(answer) => in_language(ok(answer), &answer.language),
        CatalogReply::Changes(answer) => ok(answer),
    }
}

/// The answer 200 with the JSON of `content`.
fn ok(content: &impl Serialize) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
        Err(_) => internal(),
    }
}

/// `response`, whose texts are in `language` because of `Accept-Language` (API-7.2).
fn in_language(response: Response, language: &NonEmptyText) -> Response {
    let mut response = with_header(response, CONTENT_LANGUAGE, language.as_str());
    let vary = HeaderValue::from_static("Accept-Language");
    response.headers_mut().insert(VARY, vary);
    response
}

/// `response` with the version of its catalog, a strong entity tag (API-7.1).
fn tagged(response: Response, version: &CatalogVersion) -> Response {
    with_header(response, ETAG, &format!("\"{}\"", version.as_str()))
}

fn with_header(mut response: Response, name: HeaderName, value: &str) -> Response {
    match HeaderValue::from_str(value) {
        Ok(value) => {
            response.headers_mut().insert(name, value);
            response
        }
        Err(_) => internal(),
    }
}
