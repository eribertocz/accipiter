//! What a replica does to know the marks of the purges (CCH-7.4a): it reads them all once, and then
//! only the new ones. What is read is applied to the memory tier in order, and applying it twice
//! changes nothing.

use std::sync::Arc;
use std::time::Duration;

use accipiter_ports::{
    Clock, ManifestId, MonotonicInstant, ObjectStore, PortFuture, PublicationVersions,
    PurgeFailure, PurgeRange,
};
use tokio::time::{sleep, timeout};

use crate::marks::{MarkStore, MarksUnread};
use crate::memory::Memory;
use crate::rules::Covered;
use crate::source::Source;
use crate::together::together;

/// The marks read at the same time when a replica starts.
const READ_TOGETHER: u64 = 16;

/// How long to wait before asking again a catalog that failed.
const PAUSE: Duration = Duration::from_secs(1);

/// Who reads the marks again when an entry of the shared tier names one that this replica does not
/// know (CCH-7.4).
pub(crate) trait MarksAgain: Send + Sync {
    /// Reads the new marks and applies them. A failure is no answer: the mark stays unknown.
    fn read_again(&self) -> PortFuture<'_, ()>;
}

impl<S: ObjectStore> MarksAgain for MarkReader<S> {
    fn read_again(&self) -> PortFuture<'_, ()> {
        Box::pin(async {
            let _told = self.read().await;
        })
    }
}

/// The marks of an installation, as one replica reads them.
pub(crate) struct MarkReader<S> {
    /// The marks in the durable place.
    pub(crate) store: MarkStore<S>,
    memory: Arc<Memory>,
    publications: Arc<dyn PublicationVersions>,
    clock: Arc<dyn Clock>,
    /// How long a reading of the marks waits for the catalog: half an interval.
    patience: Duration,
    source: Source,
}

impl<S: ObjectStore> MarkReader<S> {
    /// The reader of the marks of `store`, which applies them to `memory`. The publications of
    /// `publications` say what a purge of one covers, for at most half of `interval`, which is how
    /// often the marks are read.
    pub(crate) fn new(
        store: MarkStore<S>,
        memory: Arc<Memory>,
        publications: Arc<dyn PublicationVersions>,
        interval: Duration,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            memory,
            publications,
            clock,
            patience: interval / 2,
            source: Source::new("the marks of the purges cannot be read"),
        }
    }

    /// As [`Self::read_new`], and tells once when the marks begin or cease to be read.
    pub(crate) async fn read(&self) -> Result<(), MarksUnread> {
        let read = self.read_new().await;
        self.source.ended(&read);
        read
    }

    /// Reads the marks not known yet and applies them, in order.
    ///
    /// # Errors
    ///
    /// [`MarksUnread`] when one of them cannot be read.
    pub(crate) async fn read_new(&self) -> Result<(), MarksUnread> {
        let began = self.clock.now_monotonic();
        let (last, _) = self.memory.marks();
        let mut next = match last {
            Some(last) => last,
            None => self.read_first_marks(began).await?,
        } + 1;
        while let Some(covered) = self.read_mark(next, began).await? {
            self.memory.purge(next, covered);
            next += 1;
        }
        self.memory.marks_read(began);
        Ok(())
    }

    /// Reads the marks once, from the last one back to the last of range `all` (CCH-7.4a), and
    /// applies them together; the number of the last one.
    async fn read_first_marks(&self, began: MonotonicInstant) -> Result<u64, MarksUnread> {
        let last = self.store.last().await?;
        let mut read = Vec::new();
        let mut above = last;
        while above > 0 && !read.iter().any(|(_, covered)| *covered == Covered::All) {
            let first = above.saturating_sub(READ_TOGETHER) + 1;
            let numbers = (first..=above).rev();
            let marks = together(numbers.map(|number| async move {
                let covered = self.read_mark(number, began).await?;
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
            self.memory.purge(number, covered);
        }
        Ok(last)
    }

    /// What the mark `number` covers, in a reading of the marks that began at `began`; `None` when
    /// there is no such mark yet.
    async fn read_mark(
        &self,
        number: u64,
        began: MonotonicInstant,
    ) -> Result<Option<Covered>, MarksUnread> {
        let Some(range) = self.store.read(number).await? else {
            return Ok(None);
        };
        Ok(Some(match range {
            PurgeRange::All => Covered::All,
            PurgeRange::Table(table) => Covered::Table(table),
            PurgeRange::Publication(manifest_id) => {
                let passed = self.clock.now_monotonic().duration_since(began);
                let left = self.patience.saturating_sub(passed);
                // What the catalog does not say in time may be anything (CCH-7.4b): the marks never
                // wait for it.
                let given = timeout(left, self.given(&manifest_id)).await;
                given.unwrap_or(Covered::All)
            }
        }))
    }

    /// What the purge of the publication `manifest_id` covers, asked for until the catalog
    /// answers: everything when it no longer has its manifest (CCH-7.4).
    async fn given(&self, manifest_id: &ManifestId) -> Covered {
        loop {
            match self.introduced(manifest_id).await {
                Ok(covered) => return covered,
                Err(PurgeFailure::ManifestUnknown) => return Covered::All,
                Err(PurgeFailure::Unavailable) => sleep(PAUSE).await,
            }
        }
    }

    /// What `range` covers, with the versions of its publication.
    pub(crate) async fn covered(&self, range: PurgeRange) -> Result<Covered, PurgeFailure> {
        Ok(match range {
            PurgeRange::All => Covered::All,
            PurgeRange::Table(table) => Covered::Table(table),
            PurgeRange::Publication(manifest_id) => self.introduced(&manifest_id).await?,
        })
    }

    /// The versions that the publication `manifest_id` introduced.
    async fn introduced(&self, manifest_id: &ManifestId) -> Result<Covered, PurgeFailure> {
        let introduced = self.publications.introduced(manifest_id).await;
        let introduced = introduced.map_err(|_| PurgeFailure::Unavailable)?;
        let introduced = introduced.ok_or(PurgeFailure::ManifestUnknown)?;
        Ok(Covered::Versions(introduced.into_iter().collect()))
    }
}
