//! The content of the request and of the state of a job, as JSON, before it is sealed (JOB-1.4a).
//! An instant is the decimal number of nanoseconds since the Unix epoch.

mod reading;

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{
    ExportFormat, Identity, IssuerId, JobPhase, JobPin, JobPlace, JobRecord, JobRequest, JobRun,
    JobWork, Lane, ManifestId, ModelVersion, RequestOwner, Scope, Segment, StoreError,
    StoredResult, Subject, UserType, UtcTimestamp,
};
use serde_json::{Map, Value, json};

use reading::{Content, child};

/// The kinds of user with their names here.
const USER_TYPES: [(UserType, &str); 3] = [
    (UserType::Internal, "internal"),
    (UserType::External, "external"),
    (UserType::Machine, "machine"),
];

fn bytes(content: &Value) -> Result<Vec<u8>, StoreError> {
    serde_json::to_vec(content).map_err(|_| StoreError::Unavailable)
}

fn instant(at: UtcTimestamp) -> Value {
    Value::from(at.unix_nanoseconds().to_string())
}

fn instant_or_null(at: Option<UtcTimestamp>) -> Value {
    at.map_or(Value::Null, instant)
}

/// The content of `request`.
pub(super) fn request_bytes(request: &JobRequest) -> Result<Vec<u8>, StoreError> {
    let (identity, pin) = (&request.identity, &request.pin);
    let user_type = USER_TYPES
        .iter()
        .find(|(kind, _)| *kind == identity.user_type);
    bytes(&json!({
        "identity": {
            "issuer_id": identity.issuer_id.as_str(),
            "subject": identity.subject.as_str(),
            "user_type": user_type.map(|(_, name)| name),
            "lane": identity.lane.as_str(),
            "scopes": identity.scopes.iter().map(|scope| scope.name()).collect::<Vec<_>>(),
            "roles": identity.roles,
            "attributes": identity.attributes,
            "actor": identity.actor,
            "token_id": identity.token_id,
            "expires_at": instant(identity.expires_at),
        },
        "door": request.door,
        "request": request.request,
        "pin": {
            "session_id": pin.session_id,
            "past_session": pin.past_session,
            "model": pin.model.as_str(),
            "manifest_id": pin.manifest_id.as_str(),
            "reference_time": pin.reference_time,
            "time_zone": pin.time_zone,
        },
    }))
}

/// The request in `content`; `None` when it has another form.
pub(super) fn parse_request(content: &[u8]) -> Option<JobRequest> {
    let content: Content = serde_json::from_slice(content).ok()?;
    let pin = child(&content, "pin")?;
    Some(JobRequest {
        identity: identity(child(&content, "identity")?)?,
        door: reading::value(&content, "door")?,
        request: reading::value(&content, "request")?,
        pin: JobPin {
            session_id: reading::value(pin, "session_id")?,
            past_session: reading::value(pin, "past_session")?,
            model: ModelVersion::new(reading::text(pin, "model")?)?,
            manifest_id: ManifestId::new(reading::text(pin, "manifest_id")?)?,
            reference_time: reading::value(pin, "reference_time")?,
            time_zone: reading::value(pin, "time_zone")?,
        },
    })
}

fn identity(content: &Content) -> Option<Identity> {
    let kind = reading::text(content, "user_type")?;
    let scopes: Vec<String> = reading::value(content, "scopes")?;
    Some(Identity {
        issuer_id: IssuerId::new(reading::value(content, "issuer_id")?).ok()?,
        subject: Subject::new(reading::value(content, "subject")?).ok()?,
        user_type: USER_TYPES.iter().find(|(_, name)| *name == kind)?.0,
        lane: Lane::new(reading::value(content, "lane")?),
        scopes: scopes
            .iter()
            .map(|name| Scope::from_name(name))
            .collect::<Option<BTreeSet<_>>>()?,
        roles: reading::value(content, "roles")?,
        attributes: reading::value(content, "attributes")?,
        actor: reading::value(content, "actor")?,
        token_id: reading::value(content, "token_id")?,
        expires_at: reading::instant(content, "expires_at")?,
    })
}

/// The content of `record`.
pub(super) fn record_bytes(record: &JobRecord) -> Result<Vec<u8>, StoreError> {
    bytes(&json!({
        "work": work_value(record.work),
        "issuer_id": record.owner.issuer_id.as_str(),
        "subject": record.owner.subject.as_str(),
        "created_at": instant(record.created_at),
        "manifest_id": record.manifest_id.as_ref().map(ManifestId::as_str),
        "runs": record.runs,
        "interruptions": record.interruptions,
        "state": record.phase.state(),
        "phase": phase_value(&record.phase),
    }))
}

fn work_value(work: JobWork) -> Value {
    match work {
        JobWork::Query => json!("query"),
        JobWork::Export(ExportFormat::Parquet) => json!("parquet"),
        JobWork::Export(ExportFormat::Arrow) => json!("arrow"),
        JobWork::Pages(rows) => json!({ "page_rows": rows }),
        JobWork::Batch => json!("batch"),
    }
}

/// The work that [`work_value`] wrote.
fn work(content: &Content) -> Option<JobWork> {
    let Some(name) = reading::text(content, "work") else {
        let rows: NonZeroU64 = reading::value(child(content, "work")?, "page_rows")?;
        return Some(JobWork::Pages(rows));
    };
    Some(match name {
        "query" => JobWork::Query,
        "parquet" => JobWork::Export(ExportFormat::Parquet),
        "arrow" => JobWork::Export(ExportFormat::Arrow),
        "batch" => JobWork::Batch,
        _ => return None,
    })
}

fn phase_value(phase: &JobPhase) -> Value {
    match phase {
        JobPhase::Queued { since } => json!({ "since": instant(*since) }),
        JobPhase::Running(run) => json!({
            "in_background": run.place == JobPlace::Background,
            "started_at": instant(run.started_at),
            "renewals": run.renewals,
            "rows": run.rows,
            "stored_bytes": run.stored_bytes,
        }),
        JobPhase::Succeeded {
            started_at,
            finished_at,
            result,
            read_until,
        } => json!({
            "started_at": instant(*started_at),
            "finished_at": instant(*finished_at),
            "result": result_value(result),
            "read_until": instant_or_null(*read_until),
        }),
        JobPhase::Stopped {
            started_at,
            finished_at,
            cancelled: _,
            error,
        } => json!({
            "started_at": instant_or_null(*started_at),
            "finished_at": instant(*finished_at),
            "error": error,
        }),
        JobPhase::Expired {
            started_at,
            finished_at,
            expired_at,
            read_until,
            code,
        } => json!({
            "started_at": instant(*started_at),
            "finished_at": instant(*finished_at),
            "expired_at": instant(*expired_at),
            "read_until": instant_or_null(*read_until),
            "code": code.text(),
        }),
    }
}

fn result_value(result: &StoredResult) -> Value {
    json!({
        "run": result.run,
        "parts": result.parts,
        "stored_bytes": result.stored_bytes,
        "rows": result.rows,
        "bytes": result.bytes,
        "fingerprint": result.fingerprint,
        "computed_at": instant(result.computed_at),
        "plan_hash": result.plan_hash,
        "cache_key": result.cache_key,
        "engine_version": result.engine_version,
        "expires_at": instant(result.expires_at),
        "segments": result.segments.iter().map(|it| [it.parts, it.rows]).collect::<Vec<_>>(),
    })
}

/// The state of the job `job_id` in `content`; `None` when it has another form.
pub(super) fn parse_record(content: &[u8], job_id: RequestId) -> Option<JobRecord> {
    let content: Content = serde_json::from_slice(content).ok()?;
    Some(JobRecord {
        job_id,
        work: work(&content)?,
        owner: RequestOwner {
            issuer_id: IssuerId::new(reading::value(&content, "issuer_id")?).ok()?,
            subject: Subject::new(reading::value(&content, "subject")?).ok()?,
        },
        created_at: reading::instant(&content, "created_at")?,
        manifest_id: match reading::value::<Option<String>>(&content, "manifest_id")? {
            Some(manifest_id) => Some(ManifestId::new(&manifest_id)?),
            None => None,
        },
        runs: reading::value(&content, "runs")?,
        interruptions: reading::value(&content, "interruptions")?,
        phase: phase(reading::text(&content, "state")?, child(&content, "phase")?)?,
    })
}

fn phase(state: &str, content: &Content) -> Option<JobPhase> {
    let at = |name: &str| reading::instant(content, name);
    Some(match state {
        "queued" => JobPhase::Queued {
            since: at("since")?,
        },
        "running" => JobPhase::Running(JobRun {
            place: if reading::value(content, "in_background")? {
                JobPlace::Background
            } else {
                JobPlace::Caller
            },
            started_at: at("started_at")?,
            renewals: reading::value(content, "renewals")?,
            rows: reading::value(content, "rows")?,
            stored_bytes: reading::value(content, "stored_bytes")?,
        }),
        "succeeded" => JobPhase::Succeeded {
            started_at: at("started_at")?,
            finished_at: at("finished_at")?,
            result: result(child(content, "result")?)?,
            read_until: at("read_until"),
        },
        "failed" | "cancelled" => JobPhase::Stopped {
            started_at: at("started_at"),
            finished_at: at("finished_at")?,
            cancelled: state == "cancelled",
            error: reading::value(content, "error")?,
        },
        "expired" => JobPhase::Expired {
            started_at: at("started_at")?,
            finished_at: at("finished_at")?,
            expired_at: at("expired_at")?,
            read_until: at("read_until"),
            code: ErrorCode::from_text(reading::text(content, "code")?)?,
        },
        _ => return None,
    })
}

fn result(content: &Map<String, Value>) -> Option<StoredResult> {
    Some(StoredResult {
        run: reading::value(content, "run")?,
        parts: reading::value(content, "parts")?,
        stored_bytes: reading::value(content, "stored_bytes")?,
        rows: reading::value(content, "rows")?,
        bytes: reading::value(content, "bytes")?,
        fingerprint: reading::value(content, "fingerprint")?,
        computed_at: reading::instant(content, "computed_at")?,
        plan_hash: reading::value(content, "plan_hash")?,
        cache_key: reading::value(content, "cache_key")?,
        engine_version: reading::value(content, "engine_version")?,
        expires_at: reading::instant(content, "expires_at")?,
        segments: reading::value::<Vec<[u64; 2]>>(content, "segments")?
            .into_iter()
            .map(|[parts, rows]| Segment { parts, rows })
            .collect(),
    })
}
