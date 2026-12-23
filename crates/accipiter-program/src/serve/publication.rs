//! Adopting the publications of Mergus: once at start-up, then at every read of the pointer,
//! every `sessions.publication_poll_seconds` by the injected clock (SES-6.1 to SES-6.6). Each read
//! takes the pointer first and the markers of the withdrawn publications afterwards, and only then
//! adopts; a withdrawn publication is never offered, and its results leave the cache (SES-6.8).
//!
//! A read takes the pointer of `mergus.environment`; when it names a manifest other than the one
//! offered, the publication is adopted with the steps of SES-6.2, in their order: the manifest,
//! checked against its contract, and the catalog documents; the active model, when there is
//! one, validated against the catalog state in Menura's strict mode (SES-6.3); then its entry in
//! the list of adoptions (SES-6.6), and only then is it offered, in one step (SES-6.5). A failed
//! adoption keeps the publication offered, raises exactly one alarm, `model_incompatible` or
//! `publication_rejected`, with its reason (OPS-5.7), records the `system` event
//! `publication_rejected` (AUD-3.5), and is tried again at the next read (SES-6.4). At start-up
//! a failure still lets Accipiter start, and data requests receive
//! `ACC_REC_NO_DATA_PUBLICATION` until a publication is adopted (REC-5.3).

mod catalog;
mod start;

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{
    ActiveModelState, ActiveModels, AuditEvent, AuditTrail, Clock, CurrentPublication, ManifestId,
    Markers, ObjectStore, ReadOnlyStore, Status, SystemAction, SystemEvent, WithdrawalWatch,
};
use accipiter_semantic::validate_model;
use accipiter_session::{
    AdoptionFailure, AdoptionList, MergusEnvironment, Publication, Publications, read_manifest,
    read_pointer,
};

use super::readings::{Readings, WAKE_INTERVAL};

pub use catalog::{Catalog, open_catalog};
pub(super) use start::adopted_with_cache;

/// The alarm of a withdrawn publication that the pointer names, or that was offered (SES-6.8).
const PUBLICATION_WITHDRAWN: &str = "publication_withdrawn";

/// Where the publications are adopted from: the Mergus catalog and the environment whose pointer
/// is read (SES-6.1).
pub struct AdoptionSource {
    /// The Mergus catalog, kept for as long as the program serves.
    pub catalog: &'static Catalog,
    /// `mergus.environment`.
    pub environment: MergusEnvironment,
}

/// What an adoption reads and writes besides the catalog and the list.
pub struct AdoptionServices {
    /// The active model, validated against each new publication (SES-6.2).
    pub models: Arc<dyn ActiveModels>,
    /// The audit log, where a failed adoption is recorded (AUD-3.5).
    pub audit: Arc<dyn AuditTrail>,
    /// What lists the withdrawn publications and tells the cache of them (SES-6.8).
    pub cache: Arc<dyn WithdrawalWatch>,
    /// The injected clock: the time of an adoption and of each read (ENG-4.2).
    pub clock: Arc<dyn Clock>,
}

/// The adoption of the publications of one environment by one replica.
pub struct Adopter<S, C> {
    list: AdoptionList<S, C>,
    publications: Arc<Publications>,
    services: AdoptionServices,
    reads: Readings,
}

impl<S: ObjectStore, C: ReadOnlyStore> Adopter<S, C> {
    /// The adoption into `publications` of what `list` names in its catalog, read every
    /// `interval`, with `services`.
    pub fn new(
        list: AdoptionList<S, C>,
        publications: Arc<Publications>,
        interval: Duration,
        services: AdoptionServices,
    ) -> Self {
        let reads = Readings::every(interval, Arc::clone(&services.clock));
        Self {
            list,
            publications,
            services,
            reads,
        }
    }

    /// Reads the pointer when the interval has passed since the last read, or when it was never
    /// read (SES-6.1).
    pub async fn read_when_due(&self) {
        if self.reads.begin_if_due() {
            self.read_now().await;
        }
    }

    /// Reads the pointer now and adopts the publication it names when it is new (SES-6.1,
    /// SES-6.2); a failure is handled as SES-6.4 states.
    pub async fn read(&self) {
        self.reads.begin();
        self.read_now().await;
    }

    /// The pointer first, then the markers, then the adoption (SES-6.8): Mergus writes a marker
    /// before it moves the pointer, so a pointer that left a withdrawn publication is always read
    /// with its marker.
    async fn read_now(&self) {
        let named = read_pointer(self.list.catalog(), self.list.environment()).await;
        let markers = self.services.cache.read_markers().await;
        if let Some(markers) = &markers {
            self.publications.withdraw(&markers.marked);
            self.forget(markers).await;
        }
        let is_named_withdrawn =
            matches!(&named, Ok(named) if self.publications.is_withdrawn(named));
        if let Err(failure) = self.adopt_named(named, markers.is_some()).await {
            self.reject(failure).await;
        }
        if is_named_withdrawn || self.publications.lost_its_offer() {
            raise(
                PUBLICATION_WITHDRAWN,
                "the publication of Mergus is withdrawn",
            );
        }
    }

    /// Removes from the cache what the publications of `markers` introduced (CCH-6.3), and records
    /// each withdrawal it did not know (CCH-6.4). What cannot be read stops the cache by itself
    /// once it is too old, not the adoption (CCH-6.3a).
    async fn forget(&self, markers: &Markers) {
        for withdrawal in self.services.cache.withdraw(markers).await {
            let event = AuditEvent::PublicationWithdrawn(withdrawal);
            if self.services.audit.record(&event).await.is_err() {
                tracing::warn!(
                    event = "publication_withdrawn",
                    reason = "the audit log did not confirm the record"
                );
            }
        }
    }

    /// Adopts the publication `named` by the pointer, unless it is the one offered or it is
    /// withdrawn, which is no failure (SES-6.8). Nothing is adopted when the markers were not
    /// listed.
    async fn adopt_named(
        &self,
        named: Result<ManifestId, AdoptionFailure>,
        is_listed: bool,
    ) -> Result<(), AdoptionFailure> {
        let named = named?;
        if !is_listed {
            return Err(AdoptionFailure::MarkersUnread);
        }
        let is_offered = self.publications.manifest_id().as_ref() == Some(&named);
        if is_offered || self.publications.is_withdrawn(&named) {
            return Ok(());
        }
        let publication = read_manifest(self.list.catalog(), &named).await?;
        self.validate(&publication).await?;
        let adopted_at = self.services.clock.now_utc();
        let entry = self.list.record(&publication, adopted_at).await?;
        self.publications.adopt(publication, entry.adopted_at());
        Ok(())
    }

    /// Validates the active model, if any, against the catalog state of `publication`, in
    /// Menura's strict mode (SES-6.3).
    async fn validate(&self, publication: &Publication) -> Result<(), AdoptionFailure> {
        let active = self
            .services
            .models
            .active_model()
            .await
            .map_err(|_| AdoptionFailure::ActiveModelUnreadable)?;
        match active {
            ActiveModelState::None => Ok(()),
            ActiveModelState::Active(model) => {
                validate_model(model.content(), &publication.catalog)
                    .map(|_valid| ())
                    .map_err(|_| AdoptionFailure::ModelInvalid)
            }
        }
    }

    /// Raises the one alarm of `failure` and records the `system` event `publication_rejected`
    /// (SES-6.4, AUD-3.5). A record the audit log does not confirm is reported as a technical
    /// event: the publication offered stays as it is either way.
    async fn reject(&self, failure: AdoptionFailure) {
        raise(failure.alarm(), failure.reason());
        let event = AuditEvent::System(SystemEvent {
            action: SystemAction::PublicationRejected,
            status: Status::Ok,
        });
        if self.services.audit.record(&event).await.is_err() {
            tracing::warn!(
                event = "publication_rejected",
                reason = "the audit log did not confirm the record"
            );
        }
    }
}

impl<S: ObjectStore + 'static, C: ReadOnlyStore + 'static> Adopter<S, C> {
    /// Reads the pointer in the background whenever a read is due, until the runtime stops
    /// (SES-6.1).
    pub fn watch(self: Arc<Self>) {
        drop(tokio::spawn(async move {
            loop {
                tokio::time::sleep(WAKE_INTERVAL).await;
                self.read_when_due().await;
            }
        }));
    }
}

/// Raises `alarm`: the metric `accipiter_alarms_total` with the label `type`, and a technical
/// event with the fixed `reason` (OPS-5.7, SES-6.4).
fn raise(alarm: &'static str, reason: &'static str) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = alarm,
        value = 1_u64
    );
    tracing::warn!(alarm, reason);
}

#[cfg(test)]
mod tests;
