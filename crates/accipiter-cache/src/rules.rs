//! What makes a result unusable: the versions that withdrawn publications introduced (CCH-6) and
//! the marks of the purges (CCH-7), each with the age of what is known (CCH-6.3a, CCH-7.4b).
//!
//! Every question is answered by looking at the versions of one result. None depends on how many
//! entries there are.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use accipiter_ports::{
    CacheMark, DataVersion, DataVersions, IntroducedVersions, ManifestId, MonotonicInstant,
    ReadVersions, UtcTimestamp,
};

/// What a mark covers, once the versions of its publication are known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Covered {
    /// Every result.
    All,
    /// Those with a version of this table.
    Table(String),
    /// Those with one of these versions.
    Versions(Vec<DataVersion>),
}

impl Covered {
    /// Whether it covers a result of `versions`.
    pub(crate) fn has(&self, versions: &DataVersions) -> bool {
        match self {
            Self::All => true,
            Self::Table(table) => versions.as_slice().iter().any(|own| own.table == *table),
            Self::Versions(covered) => any_of(versions, covered),
        }
    }
}

/// Whether one of `versions` is in `covered`.
pub(crate) fn any_of(versions: &DataVersions, covered: &[DataVersion]) -> bool {
    covered
        .iter()
        .any(|version| versions.as_slice().binary_search(version).is_ok())
}

/// Whether what the replica knows lets it use the cache now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Knowledge {
    /// It does.
    Enough,
    /// The withdrawn publications are not known: no use, but the entries stay (CCH-6.3a).
    NoWithdrawals,
    /// The marks are not known: no use, and the entries leave (CCH-7.3).
    NoMarks,
}

/// The marks known, as the last number that covers each thing.
#[derive(Debug, Default)]
struct Marks {
    /// The number of the last one, 0 before the first; `None` until they were read.
    last: Option<u64>,
    /// The number of the last of range `all`.
    all: u64,
    tables: HashMap<String, u64>,
    versions: HashMap<DataVersion, u64>,
    /// The entries each one removed, for the purge that wrote it, since the last `all`.
    removed: BTreeMap<u64, u64>,
}

impl Marks {
    /// The number of the last mark that covers a result of `versions`.
    fn covering(&self, versions: &DataVersions) -> u64 {
        let own = versions.as_slice().iter().map(|version| {
            let table = self.tables.get(&version.table).copied();
            table.max(self.versions.get(version).copied()).unwrap_or(0)
        });
        own.max().unwrap_or(0).max(self.all)
    }
}

/// The rules of one replica.
#[derive(Debug, Default)]
pub(crate) struct Rules {
    /// Twice the interval at which the pointer is read; `None` when nobody tells the cache of
    /// purges and withdrawals.
    limit: Option<Duration>,
    /// Each withdrawn publication known, with what it introduced while its window lasts.
    withdrawn: HashMap<ManifestId, Option<IntroducedVersions>>,
    withdrawn_versions: HashSet<DataVersion>,
    withdrawals_read: Option<MonotonicInstant>,
    marks: Marks,
    marks_read: Option<MonotonicInstant>,
}

impl Rules {
    /// The rules of a replica that is told of them every `interval`: until it was told once, it
    /// uses no cache.
    pub(crate) fn told_every(interval: Duration) -> Self {
        Self {
            limit: Some(interval.saturating_mul(2)),
            ..Self::default()
        }
    }

    /// Whether what is known at `now` is recent enough (CCH-6.3a, CCH-7.4b).
    pub(crate) fn knowledge(&self, now: MonotonicInstant) -> Knowledge {
        let Some(limit) = self.limit else {
            return Knowledge::Enough;
        };
        let age = |read: Option<MonotonicInstant>| read.map(|read| now.duration_since(read));
        if age(self.marks_read).is_none_or(|age| age > limit) {
            Knowledge::NoMarks
        } else if age(self.withdrawals_read).is_none_or(|age| age >= limit) {
            Knowledge::NoWithdrawals
        } else {
            Knowledge::Enough
        }
    }

    /// Whether a result of `versions`, whose execution began when the last mark known was
    /// `number`, can be used (CCH-6.3, CCH-7.4). A number that is not known yet says that a mark
    /// was not read.
    pub(crate) fn allow(&self, versions: &DataVersions, number: u64) -> bool {
        let is_after = self.marks.covering(versions) <= number && number <= self.last_mark();
        is_after && !self.is_withdrawn(versions)
    }

    fn is_withdrawn(&self, versions: &DataVersions) -> bool {
        let mut versions = versions.as_slice().iter();
        versions.any(|version| self.withdrawn_versions.contains(version))
    }

    /// Whether a request that arrives at `now` may share an execution of `reads` that began at
    /// `began` (REC-9.1a). When not every version is known, any later mark may cover it. A replica
    /// that no longer reads the marks shares nothing that a purge it does not know of may cover.
    pub(crate) fn may_share(
        &self,
        reads: &ReadVersions,
        began: CacheMark,
        now: MonotonicInstant,
    ) -> bool {
        let covered = if reads.complete {
            self.marks.covering(&reads.known) > began.number
        } else {
            self.last_mark() > began.number
        };
        let is_recent = match (self.limit, began.began) {
            (Some(limit), Some(began)) => {
                self.knowledge(now) == Knowledge::Enough || now.duration_since(began) < limit
            }
            _ => true,
        };
        !covered && !self.is_withdrawn(&reads.known) && is_recent
    }

    /// The number of the last mark, 0 when none is known.
    pub(crate) fn last_mark(&self) -> u64 {
        self.marks.last.unwrap_or(0)
    }

    /// The same, or `None` until the marks were read.
    pub(crate) const fn known_mark(&self) -> Option<u64> {
        self.marks.last
    }

    /// The marks that count: those after the last of range `all` (CCH-7.4a).
    pub(crate) fn counted_marks(&self) -> u64 {
        self.last_mark().saturating_sub(self.marks.all)
    }

    /// The entries that the mark `number` removed, when it is known already.
    pub(crate) fn applied(&self, number: u64) -> Option<u64> {
        (number <= self.last_mark()).then(|| self.marks.removed.get(&number).copied().unwrap_or(0))
    }

    /// Takes note that the mark `number` covers `covered`, and that it removed `removed` entries.
    pub(crate) fn mark(&mut self, number: u64, covered: Covered, removed: u64) {
        let marks = &mut self.marks;
        marks.last = Some(number.max(marks.last.unwrap_or(0)));
        match covered {
            Covered::All => {
                marks.all = number;
                marks.tables.clear();
                marks.versions.clear();
                marks.removed.clear();
            }
            Covered::Table(table) => {
                marks.tables.insert(table, number);
            }
            Covered::Versions(versions) => {
                let versions = versions.into_iter().map(|version| (version, number));
                marks.versions.extend(versions);
            }
        }
        marks.removed.insert(number, removed);
    }

    /// Takes note that every mark written before `began` is known.
    pub(crate) fn marks_read(&mut self, began: MonotonicInstant) {
        self.marks.last = Some(self.last_mark());
        self.marks_read = self.marks_read.max(Some(began));
    }

    /// Those of `named` that are not known yet.
    pub(crate) fn unknown(&self, named: Vec<ManifestId>) -> Vec<ManifestId> {
        let unknown = named.into_iter();
        unknown
            .filter(|named| !self.withdrawn.contains_key(named))
            .collect()
    }

    /// Takes note that `manifest_id`, which introduced `introduced`, is withdrawn. Past its
    /// window no request can pin it, and only its name is kept (CCH-6.3a).
    pub(crate) fn withdraw(
        &mut self,
        manifest_id: ManifestId,
        introduced: IntroducedVersions,
        now: UtcTimestamp,
    ) {
        let kept = (now < introduced.readable_until).then_some(introduced);
        if let Some(kept) = &kept {
            let versions = kept.versions.iter().cloned();
            self.withdrawn_versions.extend(versions);
        }
        self.withdrawn.insert(manifest_id, kept);
    }

    /// Takes note that every publication withdrawn before `began` is known, and forgets what
    /// those past their window at `now` introduced.
    pub(crate) fn withdrawals_read(&mut self, began: MonotonicInstant, now: UtcTimestamp) {
        self.withdrawals_read = self.withdrawals_read.max(Some(began));
        let mut forgotten = false;
        for kept in self.withdrawn.values_mut() {
            forgotten |= kept.take_if(|kept| kept.readable_until <= now).is_some();
        }
        if forgotten {
            let kept = self.withdrawn.values().flatten();
            let versions = kept.flat_map(|kept| kept.versions.iter().cloned());
            self.withdrawn_versions = versions.collect();
        }
    }
}
