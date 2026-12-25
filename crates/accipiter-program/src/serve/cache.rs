//! The result cache of the replica, as `[cache]` declares it (CCH-1.7, CCH-11.1).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use accipiter_cache::{
    CacheKeeper, CacheKey, NoPublications, ReplicaCache, SharedParts, SharedSettings,
};
use accipiter_core::interfaces::AuditTrail;
use accipiter_core::{Clock, DataComponents, QueryPath};
use accipiter_ports::{
    AlarmChange, AlarmEvent, AuditEvent, CacheMonitor, PortFuture, PublicationVersions, PurgeWatch,
    SecurityRecord, SystemRandomness, WithdrawalWatch,
};
use accipiter_session::MergusVersions;
use accipiter_storage::places::{Place, WorkPlace};
use accipiter_storage::secrets::SecretReader;

use super::ServeFailure;
use super::keys::{CACHE_ENCRYPTION_KEY, ReadKeys};
use super::publication::AdoptionSource;
use super::readings::{Readings, WAKE_INTERVAL};
use super::secrets::failure;
use crate::configuration::CacheConfiguration;
use crate::telemetry::metrics::cache_entry_corrupt;

/// The cache of the replica, and what tells it of the purges and of the withdrawn publications.
pub(super) struct KeptCache {
    cache: Arc<ReplicaCache>,
    keeper: Arc<CacheKeeper<&'static Place>>,
    /// The settings of the shared tier, if there is one.
    shared: Option<SharedSettings>,
}

impl KeptCache {
    /// The cache of `configuration`. Without one, the same component still gathers the results
    /// that identical requests share, and stores nothing (REC-9, CCH-1.7). The marks of the
    /// purges are in the durable place `durable` and the withdrawn publications in the catalog of
    /// `source`, each read every `interval`.
    pub(super) fn new(
        configuration: &CacheConfiguration,
        durable: &'static Place,
        source: Option<&AdoptionSource>,
        interval: Duration,
        clock: &Arc<dyn Clock>,
    ) -> Self {
        let sizes = configuration.memory;
        let cache = ReplicaCache::told_every(interval, sizes, Arc::clone(clock));
        let cache = Arc::new(cache);
        let publications: Arc<dyn PublicationVersions> = match source {
            Some(source) => {
                let environment = source.environment.clone();
                Arc::new(MergusVersions::new(source.catalog, environment))
            }
            None => Arc::new(NoPublications),
        };
        let (kept, clock) = (Arc::clone(&cache), Arc::clone(clock));
        let keeper = CacheKeeper::new(kept, durable, publications, interval, clock);
        Self {
            cache,
            keeper: Arc::new(keeper),
            shared: configuration.shared.as_ref().map(|shared| shared.settings),
        }
    }

    /// What the adoption tells of each read of the pointer.
    pub(super) fn watch(&self) -> Arc<dyn WithdrawalWatch> {
        Arc::clone(&self.keeper) as _
    }

    /// The readings of the marks of the purges, one every `interval` of `clock`.
    pub(super) fn purges(&self, interval: Duration, clock: &Arc<dyn Clock>) -> PurgeReadings {
        PurgeReadings {
            purges: Arc::clone(&self.keeper) as _,
            reads: Readings::every(interval, Arc::clone(clock)),
        }
    }

    /// `path` with this cache and its administration. The shared tier works with `parts`, and
    /// keeps its size in the background of the current runtime (CCH-5.4).
    pub(super) fn serve(self, path: QueryPath, parts: CacheParts) -> QueryPath {
        if let (Some(settings), Some(parts)) = (self.shared, parts.shared()) {
            let tier = self.keeper.share(settings, parts);
            tokio::spawn(Arc::clone(tier).keep_size());
        }
        path.with_cache(self.cache)
            .with_cache_administration(self.keeper)
    }
}

/// The readings of the marks of the purges, apart from those of the Mergus catalog, which may not
/// answer (CCH-7.4b).
pub(super) struct PurgeReadings {
    purges: Arc<dyn PurgeWatch>,
    reads: Readings,
}

impl PurgeReadings {
    /// Reads the new marks when the interval has passed since the last read, or when they were
    /// never read.
    pub(super) async fn read_when_due(&self) {
        if self.reads.begin_if_due() {
            self.purges.read_purges().await;
        }
    }

    /// Reads the marks from now on, in a task of its own until the runtime stops: the cache is not
    /// used before the first read ends. In between it gives back the memory of the entries that
    /// left the cache.
    pub(super) fn watch(self) {
        drop(tokio::spawn(async move {
            loop {
                self.read_when_due().await;
                while self.purges.tidy() {
                    tokio::task::yield_now().await;
                }
                tokio::time::sleep(WAKE_INTERVAL).await;
            }
        }));
    }
}

/// The type of the alarm of an entry that does not verify (ADM-6.3).
const ENTRY_CORRUPT: &str = "cache_entry_corrupt";

/// What the shared tier of the cache of a replica works with.
pub(super) struct CacheParts {
    /// The key of the shared tier, if there is one.
    key: Option<CacheKey>,
    /// The place of the shared tier.
    work: &'static WorkPlace,
    /// The clock of the replica.
    clock: Arc<dyn Clock>,
    /// The versions of the engines that compute the results.
    engine_versions: Vec<String>,
    /// The audit log of the replica.
    audit: Arc<dyn AuditTrail>,
}

/// Records and tells each entry that does not verify (CCH-4.3).
struct CorruptEntries {
    audit: Arc<dyn AuditTrail>,
}

impl CacheMonitor for CorruptEntries {
    /// The metric and the technical log do not wait for the audit log. A record that is not
    /// confirmed stops nothing: the request goes on to its execution, which needs records of its
    /// own (AUD-1.2).
    fn entry_corrupt(&self) -> PortFuture<'_, ()> {
        Box::pin(async {
            cache_entry_corrupt(ENTRY_CORRUPT);
            let record = AuditEvent::Security(SecurityRecord::CacheEntryCorrupt);
            let alarm = AuditEvent::Alarm(AlarmEvent {
                alarm_type: ENTRY_CORRUPT,
                change: AlarmChange::Opened,
            });
            for event in [record, alarm] {
                let _recorded = self.audit.record(&event).await;
            }
        })
    }
}

impl CacheParts {
    /// The parts of the cache in front of `components`, with its shared tier in `work` under
    /// `key`.
    pub(super) fn new(
        components: &DataComponents,
        work: &'static WorkPlace,
        key: Option<CacheKey>,
    ) -> Self {
        // The lanes run the same engine, whose version counts once.
        let engines = components.executors.iter();
        let versions: BTreeSet<String> = engines
            .map(|engine| engine.engine_version().to_owned())
            .collect();
        Self {
            key,
            work,
            clock: Arc::clone(&components.clock),
            engine_versions: versions.into_iter().collect(),
            audit: Arc::clone(&components.audit),
        }
    }

    /// The parts as the tier takes them; `None` without a key.
    fn shared(self) -> Option<SharedParts> {
        Some(SharedParts {
            store: Arc::new(self.work),
            key: self.key?,
            clock: self.clock,
            randomness: Arc::new(SystemRandomness::new()),
            monitor: Arc::new(CorruptEntries { audit: self.audit }),
            engine_versions: self.engine_versions,
        })
    }
}

/// The key of the shared tier, if there is one, once it is an encryption key unlike every other
/// read before (OPS-4.3a).
///
/// # Errors
///
/// [`ServeFailure`] when the key cannot be read or is a key read before.
pub(super) fn shared_key(
    configuration: &CacheConfiguration,
    secrets: &SecretReader,
    keys: &mut ReadKeys,
) -> Result<Option<CacheKey>, ServeFailure> {
    let Some(shared) = &configuration.shared else {
        return Ok(None);
    };
    let key = secrets
        .encryption_key(&shared.key)
        .map_err(|error| failure(&error))?;
    keys.encryption(CACHE_ENCRYPTION_KEY, key.fingerprint())?;
    let key = CacheKey::new(key.as_bytes()).ok_or(ServeFailure::SecretInvalid)?;
    Ok(Some(key))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use accipiter_ports::{AuditError, RecordPosition};

    use super::*;

    /// An audit log that confirms nothing and keeps what it was asked to record.
    #[derive(Default)]
    struct Down(Mutex<Vec<AuditEvent>>);

    impl AuditTrail for Down {
        fn record<'a>(
            &'a self,
            event: &'a AuditEvent,
        ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
            self.0.lock().unwrap().push(event.clone());
            Box::pin(std::future::ready(Err(AuditError::Unavailable)))
        }
    }

    #[test]
    fn cch_4_3_a_corrupt_entry_is_a_security_record_and_an_alarm() {
        let audit = Arc::new(Down::default());
        let monitor = CorruptEntries {
            audit: Arc::clone(&audit) as _,
        };
        let runtime = tokio::runtime::Builder::new_current_thread().build();
        runtime.unwrap().block_on(monitor.entry_corrupt());
        let records = audit.0.lock().unwrap();
        assert_eq!(records.len(), 2);
        assert!(matches!(
            records[0],
            AuditEvent::Security(SecurityRecord::CacheEntryCorrupt)
        ));
        assert!(matches!(
            records[1],
            AuditEvent::Alarm(AlarmEvent {
                alarm_type: "cache_entry_corrupt",
                change: AlarmChange::Opened,
            })
        ));
    }
}
