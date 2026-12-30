//! The one record of a request to a discover function that executes no query, open from the
//! limits until the request ends (DIS-1.7a, REC-11.1).

use std::collections::BTreeMap;
use std::sync::Arc;

use accipiter_contracts::Uuid;
use accipiter_ports::{
    AuditEvent, AuditRead, DiscoverEnd, Identity, ModelVersion, ReadAction, RecordedIdentity,
    Status,
};
use serde_json::Map;
use tokio::runtime::Handle;

use super::deliveries::DeliveryInProgress;
use super::refusal::Refusal;
use super::timings::StageTimings;
use super::withdrawal::{DroppedRequest, cancellation_code};
use super::{DataComponents, DiscoverPin, Received, records};

/// What the record of a request holds, as it is known so far.
pub(super) struct Record {
    pub(super) end: Box<DiscoverEnd>,
    timings: StageTimings,
    dropped: DroppedRequest,
}

impl Record {
    /// The record of `received`, to the function whose `operationId` is `action`, by `identity`
    /// once known.
    pub(super) fn new(
        received: &Received,
        action: &'static str,
        identity: Option<&Identity>,
    ) -> Self {
        let end = DiscoverEnd {
            context: records::context(received, identity),
            action,
            model: None,
            sealed: None,
            status: Status::Ok,
            timings_ms: BTreeMap::new(),
            warnings: Vec::new(),
        };
        Self {
            end: Box::new(end),
            timings: received.timings.clone(),
            dropped: received.dropped.clone(),
        }
    }

    /// The end record, with `status` and the time of the stages that ran.
    pub(super) fn event(mut self, status: Status) -> AuditEvent {
        self.end.status = status;
        self.end.timings_ms = self.timings.milliseconds();
        AuditEvent::DiscoverEnd(self.end)
    }

    /// The end record of a request refused with `refusal`: its exact code (SES-2.6) and the
    /// warnings of the compiler (REC-6.6).
    pub(super) fn refused(mut self, refusal: &Refusal) -> AuditEvent {
        self.end.warnings.clone_from(&refusal.warnings);
        self.event(refusal.status())
    }

    /// The `audit_read` record of an answer to `identity` by `action`, with the body of the
    /// request in its sealed part only (DIS-8.1).
    pub(super) fn read(self, action: ReadAction, identity: &Identity) -> AuditEvent {
        AuditEvent::AuditRead(AuditRead {
            request_id: self.end.context.request_id,
            door: self.end.context.door,
            identity: RecordedIdentity::from(identity),
            action,
            filter: Map::new(),
            sealed: self.end.sealed,
        })
    }
}

/// The record of a request in progress, which is written exactly once, whatever happens to the
/// request: when it is dropped before its end, because the client went away or takes no data, the
/// request is recorded as cancelled (REC-11.1, REC-12.1, LIM-7.3). Each is written by a task of its
/// own, which an orderly stop waits for (ADM-10.3).
pub(super) struct OpenRecord {
    components: Arc<DataComponents>,
    open: Option<(Record, DeliveryInProgress)>,
}

impl OpenRecord {
    pub(super) fn new(
        components: Arc<DataComponents>,
        record: Record,
        in_progress: DeliveryInProgress,
    ) -> Self {
        Self {
            components,
            open: Some((record, in_progress)),
        }
    }

    /// Takes the model and the session of what the request pinned, or the session of a refused
    /// ticket that passed its checks (SES-2.8).
    pub(super) fn pinned(&mut self, pinned: &Result<DiscoverPin, (Refusal, Option<Uuid>)>) {
        let Some((Record { end, .. }, _)) = &mut self.open else {
            return;
        };
        match pinned {
            Ok(pin) => {
                end.model = pin.model.as_ref().map(|model| model.version().clone());
                end.context.session_id.clone_from(&pin.session_id);
            }
            Err((_, session_id)) => end.context.session_id.clone_from(session_id),
        }
    }

    /// Takes the model and the session that a request pinned as a query does.
    pub(super) fn pinned_as_query(
        &mut self,
        model: Option<ModelVersion>,
        session_id: Option<Uuid>,
    ) {
        if let Some((Record { end, .. }, _)) = &mut self.open {
            end.model = model;
            end.context.session_id = session_id;
        }
    }

    /// Writes the event `event` makes of the record, and answers whether the store confirmed it.
    /// The writing goes on if the request is dropped meanwhile.
    pub(super) async fn write(mut self, event: impl FnOnce(Record) -> AuditEvent) -> bool {
        let Some((record, in_progress)) = self.open.take() else {
            return false;
        };
        let written = write(Arc::clone(&self.components), event(record), in_progress);
        tokio::spawn(written).await.unwrap_or(false)
    }

    /// Leaves the request without this record, because it was counted in the one of its origin
    /// and minute (AUD-2.3), or started a query, which has its own records (DIS-1.7a).
    pub(super) fn counted_elsewhere(mut self) {
        self.open = None;
    }
}

impl Drop for OpenRecord {
    fn drop(&mut self) {
        let (Some((record, in_progress)), Ok(runtime)) = (self.open.take(), Handle::try_current())
        else {
            return;
        };
        let by = record.dropped.by();
        let event = record.event(Status::Cancelled {
            code: cancellation_code(by).text().into(),
            by,
        });
        runtime.spawn(write(Arc::clone(&self.components), event, in_progress));
    }
}

/// Records `event`, and answers whether the store confirmed it; the request is `in_progress`
/// until then.
async fn write(
    components: Arc<DataComponents>,
    event: AuditEvent,
    in_progress: DeliveryInProgress,
) -> bool {
    let confirmed = components.audit.record(&event).await.is_ok();
    drop(in_progress);
    confirmed
}
