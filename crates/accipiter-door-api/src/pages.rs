//! The creation of a set of pages (JOB-6.2a) and of a batch (API-5.1).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_core::{FirstPage, PageSet, RequestId};
use accipiter_functions::result_value;
use accipiter_functions::stored::{read_batch, read_pages};
use accipiter_http::responses::{document_response, problem_of};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::jobs::{accepted_as, respond};
use crate::query::QueryCall;
use crate::sessions::header_ticket;

/// The answer to `POST /v1/pages` (JOB-6.2a).
#[derive(Serialize)]
struct Created<'a> {
    job: &'a Job,
    page_rows: u64,
    rows: Option<u64>,
    pages: Option<u64>,
    first_page: Option<Value>,
}

/// The answer to `POST /v1/batch` (API-5.1).
#[derive(Serialize)]
struct Batch {
    request_ids: Vec<RequestId>,
}

/// The answer to the creation of a set of pages: 200 with the set, 202 when it goes on as a job, or
/// the problem of the first check or stage that fails, which is recorded.
pub(crate) async fn create(call: &QueryCall<'_>) -> Response {
    let most = call.path.max_page_rows();
    let read = call.read_with(|ticket, body| read_pages(ticket, body, most));
    let (request, page_rows) = match read {
        Ok(read) => read,
        Err(error) => return call.refuse(error).await,
    };
    let created = call
        .path
        .create_pages(call.received, call.identity, &request, page_rows)
        .await;
    match created {
        Ok(set) => answer(call.received.request_id, &set),
        Err(document) => document_response(&document),
    }
}

/// The answer to the request `request_id` with `set`, whose first page is the document of the
/// request that read it.
fn answer(request_id: RequestId, set: &PageSet) -> Response {
    let first_page = match &set.first_page {
        Some(FirstPage {
            columns,
            batches,
            receipt,
        }) => match result_value(request_id, columns, batches, receipt, None) {
            Ok(page) => Some(page),
            Err(_) => return problem_of(ErrorCode::Internal, request_id, Map::new()),
        },
        None => None,
    };
    let created = Created {
        job: &set.job,
        page_rows: set.page_rows,
        rows: set.totals.map(|(rows, _)| rows),
        pages: set.totals.map(|(_, pages)| pages),
        first_page,
    };
    if set.totals.is_some() {
        respond(StatusCode::OK, &created)
    } else {
        accepted_as(&set.job, &created)
    }
}

/// The answer to a batch: 202 with the identifier of each of its requests, or the problem of what
/// rejects it whole, which is recorded.
pub(crate) async fn create_batch(call: &QueryCall<'_>) -> Response {
    let request_id = call.received.request_id;
    let most = call.path.max_batch_requests();
    let read = call.path.read_request(call.received, || {
        read_batch(header_ticket(call.headers), call.body, most)
    });
    let requests = match read {
        Ok(requests) => requests,
        Err(rejection) => return call.refuse(rejection.error(request_id)).await,
    };
    let created: Result<_, Box<ErrorDocument>> = call
        .path
        .create_batch(call.received, call.identity, requests)
        .await;
    match created {
        Ok(request_ids) => respond(StatusCode::ACCEPTED, &Batch { request_ids }),
        Err(document) => document_response(&document),
    }
}
