//! The jobs: their creation, their status, their list and their cancellation (JOB-1 to JOB-4); the
//! exports, which are jobs (JOB-5); and the collection of what waits in the work place.

use accipiter_contracts::common::Door as DoorName;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_core::{Collecting, Identity, JobCancellation, QueryPath, Received};
use accipiter_functions::stored::read_export;
use accipiter_http::accept::accepts;
use accipiter_http::responses::{document_response, internal, with_body};
use axum::http::header::LOCATION;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use serde::Serialize;

use crate::accept::{JSON, collected_media_type};
use crate::delivery::{Delivered, deliver};
use crate::prefer;
use crate::protected::{Door, ProtectedRequest};
use crate::query::QueryCall;
use crate::served::ServedFunction;

/// The path of the jobs, which that of one follows with its identifier.
const JOBS: &str = "/v1/jobs";

/// `GET /v1/jobs`.
#[derive(Serialize)]
struct JobList {
    jobs: Vec<Job>,
}

/// The answer to the creation of a job: 202 with the job (JOB-1.2a), or the problem of the first
/// check that fails, which is recorded.
pub(crate) async fn create(call: &QueryCall<'_>) -> Response {
    let request = match call.read() {
        Ok(request) => request,
        Err(error) => return call.refuse(error).await,
    };
    let created = call
        .path
        .create_job(call.received, call.identity, &request)
        .await;
    match created {
        Ok(job) => accepted(&job),
        Err(document) => document_response(&document),
    }
}

/// The answer to the creation of an export: 202 with its job (JOB-5.1), or the problem of the first
/// check that fails, which is recorded.
pub(crate) async fn create_export(call: &QueryCall<'_>) -> Response {
    let offers = |format| call.path.offers_exports_to(format);
    let read = call.read_with(|ticket, body| read_export(ticket, body, offers));
    let (request, format) = match read {
        Ok(read) => read,
        Err(error) => return call.refuse(error).await,
    };
    let created = call
        .path
        .create_export(call.received, call.identity, &request, format)
        .await;
    match created {
        Ok(job) => accepted(&job),
        Err(document) => document_response(&document),
    }
}

/// The answer to a request that collects what `function` delivers: the result of a job (JOB-3.1) or
/// of a request of a batch (API-5.3), a file (JOB-5.4) or a page (JOB-6.7).
pub(crate) async fn collect(
    call: &QueryCall<'_>,
    function: ServedFunction,
    request_path: &str,
) -> Response {
    let collecting = match function {
        ServedFunction::ExportFile => Collecting::File,
        ServedFunction::BatchResult => Collecting::Batch,
        // A number that is not one is of no page.
        ServedFunction::Page => Collecting::Page(segment(request_path, 4).parse().unwrap_or(0)),
        _ => Collecting::Job,
    };
    let collecting = (requested(request_path), collecting);
    let accepted = |collected| accepts(call.headers, collected_media_type(collected));
    let collected = call
        .path
        .collect(call.received, call.identity, collecting, accepted)
        .await;
    match collected {
        Ok((collected, stream)) => deliver(Delivered::of(call, collected), stream).await,
        Err(document) => document_response(&document),
    }
}

/// The answer of `function`, which delivers no data: the jobs of `identity`, one of them, or its
/// end.
pub(crate) async fn answer(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    identity: &Identity,
    function: ServedFunction,
) -> Response {
    let path: &QueryPath = door.query;
    let received = path.received(request.request_id, DoorName::Api, Purpose::Query);
    let requested = requested(request.path);
    let answered = match function {
        ServedFunction::ListJobs => {
            let jobs = path.list_jobs(&received, identity).await;
            jobs.map(|jobs| respond(StatusCode::OK, &JobList { jobs }))
        }
        ServedFunction::CancelJob => {
            path.cancel_job(&received, identity, requested)
                .await
                .map(|answer| match answer {
                    JobCancellation::Requested(job) => respond(StatusCode::ACCEPTED, &job),
                    JobCancellation::AlreadyEnded(job) => respond(StatusCode::OK, &job),
                })
        }
        _ => status(path, &received, identity, (request, function)).await,
    };
    answered.unwrap_or_else(|document| document_response(&document))
}

/// The status of the job of `request`, once it changes when the client waits for it (JOB-2.5).
async fn status(
    path: &QueryPath,
    received: &Received,
    identity: &Identity,
    (request, function): (&ProtectedRequest<'_>, ServedFunction),
) -> Result<Response, Box<ErrorDocument>> {
    let wait = prefer::wait(request.headers).map(|asked| path.job_wait(asked));
    let requested = requested(request.path);
    let job = if function == ServedFunction::ExportStatus {
        path.export_status(received, identity, requested, wait)
            .await?
    } else {
        path.job_status(received, identity, requested, wait).await?
    };
    let mut response = respond(StatusCode::OK, &job);
    if let Some(waited) = wait {
        prefer::applied(&mut response, waited);
    }
    Ok(response)
}

/// The identifier that `request_path` names, after the kind of what it is.
fn requested(request_path: &str) -> &str {
    segment(request_path, 3)
}

/// The segment of `number` of `request_path`, from 1.
fn segment(request_path: &str, number: usize) -> &str {
    request_path.split('/').nth(number).unwrap_or_default()
}

/// The answer 202 with the new job `job`, and where it is (JOB-4.3a).
pub(crate) fn accepted(job: &Job) -> Response {
    accepted_as(job, job)
}

/// The answer 202 with `content`, which the job `job` goes on with, and where that job is.
pub(crate) fn accepted_as(job: &Job, content: &impl Serialize) -> Response {
    let mut response = respond(StatusCode::ACCEPTED, content);
    let location = format!("{JOBS}/{}", job.job_id.as_str());
    if let Ok(value) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(LOCATION, value);
    }
    response
}

/// The response `status` with the JSON `content`.
pub(crate) fn respond(status: StatusCode, content: &impl Serialize) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(status, JSON, bytes),
        Err(_) => internal(),
    }
}
