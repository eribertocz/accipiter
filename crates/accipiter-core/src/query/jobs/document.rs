//! What a client reads of a job (JOB-2.4).

use accipiter_contracts::Contract as _;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::{Job, JobContract};
use accipiter_contracts::{ContractVersion, RequestId, Timestamp};
use accipiter_ports::{JobPhase, JobRecord, JobRun, UtcTimestamp};
use serde_json::{Map, Value, json};

use super::super::failures;

/// The `accipiter.job` of `record` at `now`, whose place in the queue is `position`, answering
/// `reading`.
///
/// # Errors
///
/// `ACC_INTERNAL` for an instant that has no text.
pub(super) fn job(
    record: &JobRecord,
    position: Option<u64>,
    now: UtcTimestamp,
    reading: RequestId,
) -> Result<Job, Box<ErrorDocument>> {
    written(record, position, now)
        .ok_or_else(|| Box::new(failures::code(ErrorCode::Internal, reading)))
}

fn written(record: &JobRecord, position: Option<u64>, now: UtcTimestamp) -> Option<Job> {
    let at = |at: UtcTimestamp| Timestamp::try_from(at.rfc3339_microseconds()).ok();
    let (started_at, finished_at) = record.phase.times();
    let mut job = Job {
        contract: JobContract,
        contract_version: ContractVersion::try_from(Job::VERSION.to_owned()).ok()?,
        job_id: record.job_id.into(),
        kind: record.work.kind(),
        state: record.phase.state(),
        created_at: at(record.created_at)?,
        started_at: started_at.and_then(at),
        finished_at: finished_at.and_then(at),
        queue_position: None,
        progress: None,
        result_expires_at: None,
        error: None,
        additional: Map::new(),
    };
    match &record.phase {
        JobPhase::Queued { .. } => job.queue_position = position,
        JobPhase::Running(run) => job.progress = Some(progress(run, now)),
        JobPhase::Succeeded { result, .. } => job.result_expires_at = Some(at(result.expires_at)?),
        JobPhase::Stopped {
            cancelled: false,
            error,
            ..
        } => job.error = object(error),
        JobPhase::Stopped { .. } | JobPhase::Expired { .. } => {}
    }
    Some(job)
}

/// What is known of a job that runs.
fn progress(run: &JobRun, now: UtcTimestamp) -> Map<String, Value> {
    let elapsed = now
        .unix_nanoseconds()
        .saturating_sub(run.started_at.unix_nanoseconds());
    let elapsed = u64::try_from(elapsed / 1_000_000).unwrap_or(0);
    let members = [
        ("elapsed_ms".to_owned(), json!(elapsed)),
        ("rows".to_owned(), json!(run.rows)),
    ];
    members.into_iter().collect()
}

fn object(error: &ErrorDocument) -> Option<Map<String, Value>> {
    match serde_json::to_value(error) {
        Ok(Value::Object(members)) => Some(members),
        _ => None,
    }
}
