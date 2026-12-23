//! What a replica does so that nothing withdrawn or purged comes back: it reads the withdrawn
//! publications and the marks before each read of the pointer (CCH-6.3, CCH-7.4b), and writes the
//! mark of a purge it receives (CCH-7.4).
//!
//! No lock is held while a place is read or written. What is read is applied to the cache in one
//! step, and applying it twice changes nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use accipiter_ports::{
    CacheAdministration, CacheUsage, CatalogUnread, Clock, DataVersion, ManifestId, MemoryUsage,
    ObjectStore, PortFuture, PublicationVersions, PurgeFailure, PurgeRange, Purged, Withdrawal,
    WithdrawalWatch,
};

use crate::ReplicaCache;
use crate::marks::{MarkStore, MarksUnread};
use crate::rules::Covered;
use crate::together::together;

/// The marks after the last of range `all` that make the next purge one of range `all`
/// **[Default]** (CCH-7.4a).
const MOST_MARKS: u64 = 1_000;

/// The marks read at the same time when a replica starts.
const READ_TOGETHER: u64 = 16;

/// The numbers a purge tries: each one lost was taken by the purge of another.
const MOST_ATTEMPTS: usize = 100;

/// The cache of a replica with what tells it of purges and withdrawals.
pub struct CacheKeeper<S> {
    cache: Arc<ReplicaCache>,
    marks: MarkStore<S>,
    publications: Arc<dyn PublicationVersions>,
    interval: Duration,
    clock: Arc<dyn Clock>,
    withdrawals: Source,
    purges: Source,
}

/// One of the two things a replica reads, whose failure is logged once, not at each read.
struct Source {
    reason: &'static str,
    failing: AtomicBool,
}

impl Source {
    const fn new(reason: &'static str) -> Self {
        Self {
            reason,
            failing: AtomicBool::new(false),
        }
    }

    fn ended<T, E>(&self, read: &Result<T, E>) {
        let failed = read.is_err();
        if self.failing.swap(failed, Ordering::Relaxed) != failed {
            let outcome = if failed { "unavailable" } else { "recovered" };
            tracing::warn!(source = "cache", outcome, reason = self.reason);
        }
    }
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
        Self {
            cache,
            marks: MarkStore(durable),
            publications,
            interval,
            clock,
            withdrawals: Source::new("the withdrawn publications cannot be read"),
            purges: Source::new("the marks of the purges cannot be read"),
        }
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
                // The catalog no longer has it: there is nothing to know of it (CCH-6.3a).
                Ok(None) => {}
                Err(CatalogUnread) => complete = Err(CatalogUnread),
            }
        }
        if complete.is_ok() {
            self.cache.memory.withdrawals_read(began, &named);
        }
        complete
    }

    /// Reads the marks not known yet and applies them, in order.
    async fn read_marks(&self) -> Result<(), MarksUnread> {
        let began = self.clock.now_monotonic();
        let (last, _) = self.cache.memory.marks();
        let mut next = match last {
            Some(last) => last,
            None => self.read_first_marks().await?,
        } + 1;
        while let Some(covered) = self.read_mark(next).await? {
            self.cache.memory.purge(next, covered);
            next += 1;
        }
        self.cache.memory.marks_read(began);
        Ok(())
    }

    /// Reads the marks once, from the last one back to the last of range `all` (CCH-7.4a), and
    /// applies them together; the number of the last one.
    async fn read_first_marks(&self) -> Result<u64, MarksUnread> {
        let last = self.marks.last().await?;
        let mut read = Vec::new();
        let mut above = last;
        while above > 0 && !read.iter().any(|(_, covered)| *covered == Covered::All) {
            let first = above.saturating_sub(READ_TOGETHER) + 1;
            let numbers = (first..=above).rev();
            let marks = together(numbers.map(|number| async move {
                let covered = self.read_mark(number).await?;
                Ok((number, covered.ok_or(MarksUnread)?))
            }));
            for mark in marks.await {
                read.push(mark?);
            }
            above = first - 1;
        }
        let all = read
            .iter()
            .position(|(_, covered)| *covered == Covered::All);
        read.truncate(all.map_or(read.len(), |all| all + 1));
        for (number, covered) in read.into_iter().rev() {
            self.cache.memory.purge(number, covered);
        }
        Ok(last)
    }

    /// What the mark `number` covers, with the versions of its publication; `None` when there is
    /// no such mark yet.
    async fn read_mark(&self, number: u64) -> Result<Option<Covered>, MarksUnread> {
        let Some(range) = self.marks.read(number).await? else {
            return Ok(None);
        };
        match self.covered(range).await {
            Ok(covered) => Ok(Some(covered)),
            // The catalog no longer says what the publication introduced: it may be anything.
            Err(PurgeFailure::ManifestUnknown) => Ok(Some(Covered::All)),
            Err(PurgeFailure::Unavailable) => Err(MarksUnread),
        }
    }

    async fn covered(&self, range: PurgeRange) -> Result<Covered, PurgeFailure> {
        Ok(match range {
            PurgeRange::All => Covered::All,
            PurgeRange::Table(table) => Covered::Table(table),
            PurgeRange::Publication(manifest_id) => {
                let introduced = self.publications.introduced(&manifest_id).await;
                let introduced = introduced.map_err(|_| PurgeFailure::Unavailable)?;
                Covered::Versions(introduced.ok_or(PurgeFailure::ManifestUnknown)?)
            }
        })
    }

    /// Writes the mark of `range` and applies it (CCH-7.4).
    async fn write_mark(&self, range: &PurgeRange) -> Result<Purged, PurgeFailure> {
        let covered = self.covered(range.clone()).await?;
        let unavailable = |_: MarksUnread| PurgeFailure::Unavailable;
        for _ in 0..MOST_ATTEMPTS {
            self.read_marks().await.map_err(unavailable)?;
            let (last, counted) = self.cache.memory.marks();
            let mark = last.unwrap_or(0) + 1;
            let (range, covered) = if counted >= MOST_MARKS {
                (PurgeRange::All, Covered::All)
            } else {
                (range.clone(), covered.clone())
            };
            let written = self.marks.write(mark, self.clock.now_utc(), &range).await;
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
            self.purges.ended(&self.read_marks().await);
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
