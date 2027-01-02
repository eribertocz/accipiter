//! The audit events of one data request: its context, its start and its end (REC-11.1 to
//! REC-11.3, AUD-3.5).

use std::borrow::Cow;

use accipiter_contracts::RequestId;
use accipiter_contracts::common::Lane;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    Asked, AskedFilter, AuditEvent, Form, Identity, Pinned, Plan, PlanFacts, RecordedIdentity,
    RequestContext, RequestEnd, Status,
};

use super::Received;

/// The context of every record of the request `received`, by the caller `identity` once known.
pub(super) fn context(received: &Received, identity: Option<&Identity>) -> RequestContext {
    RequestContext {
        request_id: received.request_id,
        purpose: received.purpose,
        door: received.door,
        lane: identity.and_then(lane),
        identity: identity.map(RecordedIdentity::from),
        session_id: None,
        action: received.action,
    }
}

/// The lane of `identity`, that of its issuer (IDN-2).
pub(super) fn lane(identity: &Identity) -> Option<Lane> {
    serde_json::from_value(identity.lane.as_str().into()).ok()
}

/// The status of an error document: its exact code (REC-11.3).
pub(super) fn error_status(document: &ErrorDocument) -> Status {
    Status::Error {
        code: Cow::Owned(document.code.as_str().to_owned()),
    }
}

/// The one end record of the request `received`, rejected before it started, with the time of
/// the stages it went through (AUD-3.1) and the codes of the warnings of the compiler, if any
/// (AUD-2.2, REC-6.6).
pub(super) fn rejection(
    received: &Received,
    context: RequestContext,
    status: Status,
    warnings: Vec<String>,
) -> AuditEvent {
    AuditEvent::RequestEnd(RequestEnd {
        context,
        status,
        result: None,
        timings_ms: received.timings.milliseconds(),
        warnings,
    })
}

/// What a request pinned (REC-5.4), and the session of its ticket, if any (SES-2.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PinnedFacts {
    /// The session of the ticket, if the request presented one.
    pub(super) session_id: Option<accipiter_contracts::Uuid>,
    /// Whether that session is a session in the past (RCP-2.5).
    pub(super) past_session: bool,
    /// The model version.
    pub(super) model: accipiter_ports::ModelVersion,
    /// The publication.
    pub(super) manifest_id: accipiter_ports::ManifestId,
    /// The reference time.
    pub(super) reference_time: String,
    /// The time zone.
    pub(super) time_zone: String,
}

/// The pinned part of the start record (REC-5.4).
pub(super) fn pinned(facts: &PinnedFacts) -> Pinned {
    Pinned {
        model: facts.model.as_str().to_owned(),
        manifest_id: facts.manifest_id.as_str().to_owned(),
        reference_time: facts.reference_time.clone(),
        time_zone: facts.time_zone.clone(),
    }
}

/// What was asked: the metrics and dimensions by name, and `filters`, the members the compiler
/// gave for the plan, already masked; Accipiter never parses the filter expression itself
/// (PRI-5, AUD-4.11, AUD-4.12).
///
/// `target` is the job whose result is collected, if it is (JOB-3.3).
pub(super) fn asked(
    facts: &PlanFacts,
    filters: &[AskedFilter],
    form: Form,
    target: Option<RequestId>,
) -> Asked {
    Asked {
        target: target.map(|job_id| job_id.to_string()),
        metrics: facts.metrics.clone(),
        dimensions: facts.dimensions.clone(),
        filters: filters.to_vec(),
        form,
    }
}

/// The plan, by its hash (AUD-3.3).
pub(super) fn plan(facts: &PlanFacts) -> Plan {
    Plan {
        plan_hash: facts.plan_hash.clone(),
        cache_key: facts.cache_key.clone(),
        producer: facts.producer.clone(),
        dialect: facts.dialect.clone(),
        data_source: facts.data_source.clone(),
    }
}
