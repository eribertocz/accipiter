//! The reading and the expiry of the audit log of a replica (AUD-8, AUD-9): the reader the core
//! reads through, the public seal key written to the seals place at start (AUD-8.3b), and the
//! expiry task, at start and then every hour (AUD-9.7).

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{
    AuditMonitor, AuditReading, DeclaredService, Expiry, SealKey, SystemWait, publish_seal_key,
};
use accipiter_core::SystemClock;
use accipiter_core::interfaces::{AuditReader, AuditTrail};
use accipiter_storage::places::Places;

use crate::telemetry::metrics::AuditMetrics;

/// The reader of the audit log over the durable and seals places, which compares each seal with
/// its copy by the system clock and `interval` (OPS-2.12), reports the time stamps of `services`
/// (AUD-7.8) and raises the alarm of a broken verification (AUD-8.3a).
pub(super) fn reader(
    places: &'static Places,
    interval: Duration,
    services: Vec<DeclaredService>,
) -> Arc<dyn AuditReader> {
    let reading = AuditReading::new(places.durable(), places.seals(), Arc::new(AuditMetrics));
    Arc::new(reading.with_sources(
        places.seals_copy(),
        Arc::new(SystemClock::new()),
        interval,
        services,
    ))
}

/// Writes the public key of `key` to the seals place, only if absent (AUD-8.3b). A seals place
/// that cannot be written does not stop the start (AUD-7.4): the next start writes it.
pub(super) async fn publish_key(places: &'static Places, key: &SealKey) {
    let _ = publish_seal_key(places.seals(), key).await;
}

/// Starts the expiry of the audit log of the replica whose chain is `chain_id` and whose log is
/// `trail`, keeping records `retention_days` (AUD-9.7). Without `[storage.durable_expiry]` on
/// object storage no expiry runs and the alarm `audit_expiry_failed` is raised (AUD-9.9).
pub(super) fn start_expiry(
    places: &'static Places,
    trail: Arc<dyn AuditTrail>,
    chain_id: String,
    retention_days: NonZeroU32,
) {
    let monitor: Arc<dyn AuditMonitor> = Arc::new(AuditMetrics);
    let found = places.durable_expiry();
    let Some(store) = expiry_place(found, places.durable_is_object_storage(), monitor.as_ref())
    else {
        return;
    };
    let expiry = Expiry::new(
        store,
        SystemClock::new(),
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
