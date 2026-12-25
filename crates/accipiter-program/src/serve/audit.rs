//! The reading and the expiry of the audit log of a replica (AUD-8, AUD-9): the reader the core
//! reads through, the public seal key written to the seals place at start (AUD-8.3b), and the
//! expiry task, at start and then every hour (AUD-9.7).

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{
    AuditMonitor, AuditReading, DeclaredService, Expiry, ExpirySeals, SealKey, Sealing, SystemWait,
    publish_seal_key,
};
use accipiter_core::interfaces::{AuditReader, AuditTrail, ModelVersions, RequestHistory};
use accipiter_core::{Clock, Regeneration};
use accipiter_semantic::DurableModelRegistry;
use accipiter_session::AdoptionList;
use accipiter_storage::places::{Place, Places};

use super::clock::ReplicaClock;
use super::data::DataInputs;
use super::publication::Catalog;
use crate::telemetry::metrics::AuditMetrics;

/// The reader of the audit log over the durable and seals places, which compares each seal with
/// its copy by `clock` and `interval` (OPS-2.12), reports the time stamps of `services`
/// (AUD-7.8) and raises the alarm of a broken verification (AUD-8.3a); the same reader also
/// gives the records of a kept request and decrypts their sealed part with the master key of
/// `sealing`, for the detailed levels of a receipt and the comparison only (AUD-5.3).
pub(super) fn reader(
    places: &'static Places,
    interval: Duration,
    services: Vec<DeclaredService>,
    sealing: Sealing,
    clock: Arc<dyn Clock>,
) -> (Arc<dyn AuditReader>, Arc<dyn RequestHistory>) {
    let reading = AuditReading::new(places.durable(), places.seals(), Arc::new(AuditMetrics));
    let reading = Arc::new(
        reading
            .with_sources(places.seals_copy(), clock, interval, services)
            .with_sealing(sealing),
    );
    (Arc::clone(&reading) as _, reading)
}

/// What the detailed levels of a receipt read: `history`, every version of `registry` and the
/// list of adoptions of `inputs` read again from `catalog` (RCP-5.2a).
pub(super) fn regeneration(
    inputs: &DataInputs<'_>,
    catalog: &'static Catalog,
    registry: &Arc<DurableModelRegistry<&'static Place>>,
    history: Arc<dyn RequestHistory>,
) -> Regeneration {
    let environment = inputs.sessions.environment.clone();
    let durable = inputs.places.durable();
    Regeneration {
        history,
        model_versions: Arc::clone(registry) as Arc<dyn ModelVersions>,
        adoptions: Arc::new(AdoptionList::new(durable, catalog, environment)),
    }
}

/// Writes the public key of `key` to the seals place, only if absent (AUD-8.3b). A seals place
/// that cannot be written does not stop the start (AUD-7.4): the next start writes it.
pub(super) async fn publish_key(places: &'static Places, key: &SealKey) {
    let _ = publish_seal_key(places.seals(), key).await;
}

/// Starts the expiry of the audit log of the replica whose chain is `chain_id` and whose log is
/// `trail`, keeping records `retention_days` (AUD-9.7), which verifies them against the seals place
/// before it deletes them (AUD-9.9a) and signs its summaries with `key` (AUD-9.3a). Without
/// `[storage.durable_expiry]` on object storage no expiry runs and the alarm `audit_expiry_failed`
/// is raised (AUD-9.9).
pub(super) fn start_expiry(
    places: &'static Places,
    key: SealKey,
    trail: Arc<dyn AuditTrail>,
    chain_id: String,
    retention_days: NonZeroU32,
    clock: ReplicaClock,
) {
    let monitor: Arc<dyn AuditMonitor> = Arc::new(AuditMetrics);
    let found = places.durable_expiry();
    let Some(store) = expiry_place(found, places.durable_is_object_storage(), monitor.as_ref())
    else {
        return;
    };
    let seals = ExpirySeals {
        place: places.seals(),
        key,
    };
    let expiry = Expiry::new(
        store,
        seals,
        clock,
        trail,
        chain_id,
        retention_days,
        monitor,
    );
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        if let Ok(runtime) = runtime {
            runtime.block_on(expiry.keep_running(&SystemWait::new()));
        }
    });
}

/// The place the expiry deletes through, `found`, or `None` after raising the alarm when the
/// durable place is on object storage without `[storage.durable_expiry]` (AUD-9.9).
fn expiry_place<P>(
    found: Option<P>,
    object_storage: bool,
    monitor: &dyn AuditMonitor,
) -> Option<P> {
    if found.is_none() && object_storage {
        monitor.expiry_failed();
    }
    found
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Alarms(Mutex<usize>);

    impl AuditMonitor for Alarms {
        fn integrity_broken(&self) {}
        fn expiry_failed(&self) {
            *self.0.lock().unwrap() += 1;
        }
        fn expiry_recovered(&self) {}
    }

    #[test]
    fn aud_9_9_test_case_19_object_storage_without_the_expiry_credential_raises_the_alarm() {
        let alarms = Alarms::default();
        assert_eq!(expiry_place::<u8>(None, true, &alarms), None);
        assert_eq!(
            *alarms.0.lock().unwrap(),
            1,
            "no expiry runs, the alarm is raised"
        );
        assert_eq!(expiry_place(Some(1_u8), true, &alarms), Some(1));
        assert_eq!(expiry_place::<u8>(None, false, &alarms), None);
        assert_eq!(*alarms.0.lock().unwrap(), 1);
    }
}
