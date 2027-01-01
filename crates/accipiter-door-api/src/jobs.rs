//! The jobs: their creation, their status, their list, their cancellation and the collection of
//! their results (JOB-1 to JOB-4).

use std::sync::Arc;

use accipiter_contracts::common::Door as DoorName;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_core::{Identity, JobCancellation, QueryPath, Received};
use accipiter_http::accept::accepts;
use accipiter_http::responses::{document_response, internal, with_body};
use axum::http::header::LOCATION;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use serde::Serialize;

use crate::accept::{JSON, media_type};
use crate::delivery::{Delivered, deliver};
use crate::prefer;
use crate::protected::{Door, ProtectedRequest};
use crate::query::QueryCall;
use crate::served::ServedFunction;

/// The path of the jobs; that of one is followed by its identifier.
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

/// The answer to the collection of a job: its result in the format its request asked for
/// (JOB-3.1).
pub(crate) async fn collect(call: &QueryCall<'_>, request_path: &str) -> Response {
    let collected = call
        .path
        .collect_job(
            call.received,
            call.identity,
            requested(request_path),
            |format| accepts(call.headers, media_type(format)),
        )
        .await;
    match collected {
        Ok((format, stream)) => {
            let delivered = Delivered {
                path: Arc::clone(call.path),
                identity: call.identity.clone(),
                format,
                values_limit: None,
                held_bytes: call.held_bytes,
            };
            deliver(delivered, stream).await
        }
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
        _ => status(path, &received, identity, request).await,
    };
    answered.unwrap_or_else(|document| document_response(&document))
}

/// The status of the job of `request`, once it changes when the client waits for it (JOB-2.5).
async fn status(
    path: &QueryPath,
    received: &Received,
    identity: &Identity,
    request: &ProtectedRequest<'_>,
) -> Result<Response, Box<ErrorDocument>> {
    let wait = prefer::wait(request.headers).map(|asked| path.job_wait(asked));
    let requested = requested(request.path);
    let job = path.job_status(received, identity, requested, wait).await?;
    let mut response = respond(StatusCode::OK, &job);
    if let Some(waited) = wait {
        prefer::applied(&mut response, waited);
    }
    Ok(response)
}

/// The identifier of the job that `request_path` names.
fn requested(request_path: &str) -> &str {
    let rest = request_path.strip_prefix(JOBS).unwrap_or_default();
    rest.split('/').nth(1).unwrap_or_default()
}

/// The answer 202 with the new job `job`, and where it is (JOB-4.3a).
pub(crate) fn accepted(job: &Job) -> Response {
    let mut response = respond(StatusCode::ACCEPTED, job);
    let location = format!("{JOBS}/{}", job.job_id.as_str());
    if let Ok(value) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(LOCATION, value);
    }
    response
}

/// The response `status` with the JSON `content`.
fn respond(status: StatusCode, content: &impl Serialize) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(status, JSON, bytes),
        Err(_) => internal(),
    }
}
