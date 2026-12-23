//! What a replica does so that nothing withdrawn or purged comes back: it reads the withdrawn
//! publications and the marks before each read of the pointer (CCH-6.3, CCH-7.4b), and writes the
//! mark of a purge it receives (CCH-7.4).
//!
//! No lock is held while a place is read or written. What is read is applied to the cache in one
//! step, and applying it twice changes nothing.

use std::sync::Arc;
use std::time::Duration;

use accipiter_ports::{
    CacheAdministration, CacheUsage, CatalogUnread, Clock, DataVersion, ManifestId, MemoryUsage,
    ObjectStore, PortFuture, PublicationVersions, PurgeFailure, PurgeRange, Purged, Withdrawal,
    WithdrawalWatch,
};

use crate::mark_reader::MarkReader;
use crate::marks::{MarkStore, MarksUnread};
use crate::rules::Covered;
use crate::source::Source;
use crate::{ReplicaCache, SharedParts, SharedSettings, SharedTier};

/// The marks after the last of range `all` that make the next purge one of range `all`
/// **[Default]** (CCH-7.4a).
const MOST_MARKS: u64 = 1_000;

/// The numbers a purge tries: each one lost was taken by the purge of another.
const MOST_ATTEMPTS: usize = 100;

/// The cache of a replica with what tells it of purges and withdrawals.
pub struct CacheKeeper<S> {
    cache: Arc<ReplicaCache>,
    marks: Arc<MarkReader<S>>,
    publications: Arc<dyn PublicationVersions>,
    interval: Duration,
    clock: Arc<dyn Clock>,
    withdrawals: Source,
}

impl<S: ObjectStore> CacheKeeper<S> {
    /// The keeper of `cache`, with the marks in the durable place `durable` and the publications
    /// of `publications`. The pointer is read every `interval`, by `clock`.
    pub fn new(
        cache: Arc<ReplicaCache>,
        durable: S,
        publications: Arc<dyn PublicationVersions>,
        interval: Duration,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let memory = Arc::clone(&cache.memory);
        let (named, time) = (Arc::clone(&publications), Arc::clone(&clock));
        let marks = MarkReader::new(MarkStore(durable), memory, named, time);
        Self {
            cache,
            marks: Arc::new(marks),
            publications,
            interval,
            clock,
            withdrawals: Source::new("the withdrawn publications cannot be read"),
        }
    }

    /// Gives the cache the shared tier of `settings` over `parts`, unless it has one already; the
    /// one it has. The marks and the withdrawals known hold for it too.
    pub fn share(&self, settings: SharedSettings, parts: SharedParts) -> &Arc<SharedTier>
    where
        S: 'static,
    {
        let marks = Arc::clone(&self.marks);
        self.cache.share(settings, parts, Some(marks))
    }

    /// Reads the withdrawn publications and applies those not known, each as it is read; those
    /// applied are added to `applied`, also when a later one cannot be read.
    async fn read_withdrawals(&self, applied: &mut Vec<Withdrawal>) -> Result<(), CatalogUnread> {
        let began = self.clock.now_monotonic();
        let named = self.publications.withdrawn().await?;
        let mut complete = Ok(());
        for manifest_id in self.cache.memory.unknown(&named) {
            match self.publications.introduced(&manifest_id).await {
                Ok(Some(introduced)) => {
                    applied.push(self.cache.memory.withdraw(manifest_id, introduced));
                }
                // One that is gone says no longer until when it can be pinned: it is one that
                // cannot be read (CCH-6.3a). Those read before are not asked for again.
                Ok(None) | Err(CatalogUnread) => complete = Err(CatalogUnread),
            }
        }
        if complete.is_ok() {
            self.cache.memory.withdrawals_read(began, &named);
        }
        complete
    }

    /// Writes the mark of `range` and applies it (CCH-7.4).
    async fn write_mark(&self, range: &PurgeRange) -> Result<Purged, PurgeFailure> {
        let covered = self.marks.covered(range.clone()).await?;
        let unavailable = |_: MarksUnread| PurgeFailure::Unavailable;
        for _ in 0..MOST_ATTEMPTS {
            self.marks.read_new().await.map_err(unavailable)?;
            let (last, counted) = self.cache.memory.marks();
            let mark = last.unwrap_or(0) + 1;
            let (range, covered) = if counted >= MOST_MARKS {
                (PurgeRange::All, Covered::All)
            } else {
                (range.clone(), covered.clone())
            };
            let written = self
                .marks
                .store
                .write(mark, self.clock.now_utc(), &range)
                .await;
            if written.map_err(unavailable)? {
                let removed_here = self.cache.memory.purge(mark, covered);
                return Ok(Purged {
                    mark,
                    range,
                    removed_here,
                    effective_everywhere_in_seconds: self.interval.saturating_mul(2).as_secs(),
                });
            }
        }
        Err(PurgeFailure::Unavailable)
    }
}

impl<S: ObjectStore> WithdrawalWatch for CacheKeeper<S> {
    fn refresh(&self) -> PortFuture<'_, Vec<Withdrawal>> {
        Box::pin(async move {
            self.cache.memory.check_age();
            let mut applied = Vec::new();
            let read = self.read_withdrawals(&mut applied).await;
            self.withdrawals.ended(&read);
            // A failure was told: the cache stops by itself once what it knows is too old.
            let _told = self.marks.read().await;
            for withdrawal in &applied {
                tracing::info!(
                    code = "ACC_CCH_PUBLICATION_WITHDRAWN",
                    removed = withdrawal.removed
                );
            }
            applied
        })
    }

    fn tidy(&self) -> bool {
        self.cache.memory.tidy()
    }
}

impl<S: ObjectStore> CacheAdministration for CacheKeeper<S> {
    fn usage(&self) -> Option<CacheUsage> {
        if !self.cache.on {
            return None;
        }
        let memory = &self.cache.memory;
        memory.check_age();
        let (last_mark, _) = memory.marks();
        Some(CacheUsage {
            memory: MemoryUsage {
                entries: u64::try_from(memory.entries()).unwrap_or(u64::MAX),
                bytes: memory.bytes(),
                max_bytes: memory.maximum(),
            },
            shared: self.cache.shared().map(|tier| tier.usage()),
            last_mark,
        })
    }

    fn purge<'a>(&'a self, range: &'a PurgeRange) -> PortFuture<'a, Result<Purged, PurgeFailure>> {
        Box::pin(async move {
            let purged = self.write_mark(range).await;
            match &purged {
                Ok(purged) => {
                    let kind = purged.range.name();
                    tracing::info!(code = "ACC_CCH_PURGED", kind, mark = purged.mark);
                }
                Err(PurgeFailure::Unavailable) => self.cache.memory.empty(),
                Err(PurgeFailure::ManifestUnknown) => {}
            }
            purged
        })
    }
}

impl<S> std::fmt::Debug for CacheKeeper<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CacheKeeper")
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// The manifests of `ManifestId` a keeper without a catalog knows: none.
#[derive(Debug, Clone, Copy)]
pub struct NoPublications;

impl PublicationVersions for NoPublications {
    fn withdrawn(&self) -> PortFuture<'_, Result<Vec<ManifestId>, CatalogUnread>> {
        Box::pin(std::future::ready(Err(CatalogUnread)))
    }

    fn introduced<'a>(
        &'a self,
        _manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<Vec<DataVersion>>, CatalogUnread>> {
        Box::pin(std::future::ready(Err(CatalogUnread)))
    }
}
