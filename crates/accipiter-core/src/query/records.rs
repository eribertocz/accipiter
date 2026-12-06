//! The audit events of one data request: its context, its start and its end (REC-11.1 to
//! REC-11.3, AUD-3.5).

use std::borrow::Cow;
use std::collections::BTreeMap;

use accipiter_contracts::common::Lane;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    Asked, AuditEvent, Form, Identity, Pinned, Plan, PlanFacts, RecordedIdentity, RequestContext,
    RequestEnd, Status,
};

use super::Received;

/// The context of every record of the request `received`, by the caller `identity` once known.
pub(super) fn context(received: &Received, identity: Option<&Identity>) -> RequestContext {
    RequestContext {
        request_id: received.request_id,
        purpose: received.purpose,
        door: received.door,
        lane: identity.and_then(|identity| {
            serde_json::from_value::<Lane>(identity.lane.as_str().into()).ok()
        }),
        identity: identity.map(RecordedIdentity::from),
        session_id: None,
    }
}

/// The status of an error document: its exact code (REC-11.3).
pub(super) fn error_status(document: &ErrorDocument) -> Status {
    Status::Error {
        code: Cow::Owned(document.code.as_str().to_owned()),
    }
}

/// The one end record of a request rejected before it started, with the codes of the warnings
/// of the compiler, if any (AUD-2.2, REC-6.6).
pub(super) fn rejection(
    context: RequestContext,
    status: Status,
    warnings: Vec<String>,
) -> AuditEvent {
    AuditEvent::RequestEnd(RequestEnd {
        context,
        status,
        result: None,
        timings_ms: BTreeMap::new(),
        warnings,
    })
}

/// What a request pinned (REC-5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PinnedFacts {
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

/// What was asked, by names only (AUD-3.5).
pub(super) fn asked(facts: &PlanFacts, form: Form) -> Asked {
    Asked {
        metrics: facts.metrics.clone(),
        dimensions: facts.dimensions.clone(),
        filter_members: Vec::new(),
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
