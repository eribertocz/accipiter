//! The memory tier of a replica (CCH-3.1): its entries, the order in which they leave and the
//! counter of what they take. It lives only in the memory of the process and is never written to
//! disk (CCH-4.5).
//!
//! It also knows the rules that make an entry unusable (CCH-6, CCH-7), under the same lock as the
//! entries: a request sees a purge or a withdrawal whole, or not at all.
//!
//! The lock is held only to look at or change the entries: never while a result is copied,
//! delivered or awaited.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_ports::{
    AdoptedPublication, ByteSize, CacheMark, CachedResult, Clock, DataVersion, DataVersions,
    ManifestId, MonotonicInstant, ReadVersions, ResultKey, Withdrawal,
};

use crate::budget::{Budget, Reservation};
use crate::entries::{Entry, State};
use crate::metrics::{self, Evicted, Tier};
use crate::rules::{Covered, Knowledge, Rules, Verdict, any_of};

/// The entries whose memory is given back at most while the lock is held once.
const TIDIED_AT_ONCE: usize = 256;

/// The memory tier.
pub(crate) struct Memory {
    budget: Arc<Budget>,
    state: Mutex<State>,
    clock: Arc<dyn Clock>,
}

impl Memory {
    /// An empty tier of at most `maximum` bytes under `rules`, whose kept publications expire by
    /// `clock`.
    pub(crate) fn new(maximum: ByteSize, clock: Arc<dyn Clock>, rules: Rules) -> Self {
        Self {
            budget: Arc::new(Budget::new(maximum)),
            state: Mutex::new(State::new(rules)),
            clock,
        }
    }

    /// The entries.
    pub(crate) fn entries(&self) -> usize {
        self.state().groups.entries()
    }

    /// The cap in bytes.
    pub(crate) fn maximum(&self) -> u64 {
        self.budget.maximum()
    }

    /// The bytes in use.
    pub(crate) fn bytes(&self) -> u64 {
        self.budget.used()
    }

    /// Takes note of the versions of `publication`, which a request pinned, and forgets the
    /// publications whose window ended: the list never holds more than those that can be read.
    pub(crate) fn pinned(&self, publication: &AdoptedPublication) {
        let mut state = self.state();
        if state.kept.note(publication) {
            state.kept.expire(self.clock.now_utc());
            state.place_again();
        }
    }

    /// The result under `key`, which is now the last used; none while what is known of purges and
    /// withdrawals is too old (CCH-6.3a, CCH-7.3).
    pub(crate) fn find(&self, key: &ResultKey) -> Option<Arc<CachedResult>> {
        let (found, removed) = {
            let mut state = self.state();
            match state.knowledge(self.clock.now_monotonic()) {
                Ok(()) => (state.find(key), 0),
                Err(removed) => (None, removed),
            }
        };
        self.observe_removed(Evicted::Purge, removed);
        found
    }

    /// Stores `entry` under `key` if it can be used, which it says; an entry that is already there
    /// stays.
    pub(crate) fn insert(&self, key: ResultKey, entry: Entry) -> Verdict {
        let (verdict, entries, removed) = {
            let mut state = self.state();
            let known = state.knowledge(self.clock.now_monotonic());
            let verdict = match known {
                Ok(()) => state.rules.verdict(&entry.versions, entry.mark),
                Err(_) => Verdict::Unknown,
            };
            if verdict == Verdict::Usable {
                state.insert(Arc::new(key), entry);
            }
            (verdict, state.groups.entries(), known.err().unwrap_or(0))
        };
        metrics::evicted(Tier::Memory, Evicted::Purge, removed);
        self.observe(entries);
        verdict
    }

    /// Whether a result of `versions`, whose execution began when the last mark known was `mark`,
    /// can be used now.
    pub(crate) fn verdict(&self, versions: &DataVersions, mark: u64) -> Verdict {
        let state = self.state();
        match state.rules.knowledge(self.clock.now_monotonic()) {
            Knowledge::Enough => state.rules.verdict(versions, mark),
            Knowledge::NoWithdrawals | Knowledge::NoMarks => Verdict::Unknown,
        }
    }

    /// Whether what is known of purges and withdrawals lets the cache be used now.
    pub(crate) fn is_told(&self) -> bool {
        let known = self.state().rules.knowledge(self.clock.now_monotonic());
        known == Knowledge::Enough
    }

    /// Removes every entry, whose memory is given back at once.
    pub(crate) fn clear(&self) {
        let removed = self.state().clear();
        drop(removed);
        self.observe(0);
    }

    /// Gives back the memory of some of the entries that were removed; whether some are left.
    pub(crate) fn tidy(&self) -> bool {
        let mut removed = Vec::with_capacity(TIDIED_AT_ONCE);
        let left = {
            let mut state = self.state();
            (0..TIDIED_AT_ONCE).all(|_| state.tidy_one(|slot| removed.push(slot)))
        };
        drop(removed);
        left
    }

    /// When an execution that begins now begins (CCH-7.4).
    pub(crate) fn mark(&self) -> CacheMark {
        CacheMark {
            number: self.state().rules.last_mark(),
            began: Some(self.clock.now_monotonic()),
        }
    }

    /// Whether a request that arrives now may share an execution of `reads` that began at `began`
    /// (REC-9.1a).
    pub(crate) fn may_share(&self, reads: &ReadVersions, began: CacheMark) -> bool {
        let now = self.clock.now_monotonic();
        self.state().rules.may_share(reads, began, now)
    }

    /// Applies the mark `number`, of what `covered` says, once; the entries it removed.
    pub(crate) fn purge(&self, number: u64, covered: Covered) -> u64 {
        let removed = {
            let mut state = self.state();
            if let Some(removed) = state.rules.applied(number) {
                return removed;
            }
            let removed = state.groups.detach(|versions| covered.has(versions));
            state.rules.mark(number, covered, removed);
            removed
        };
        self.observe_removed(Evicted::Purge, removed);
        removed
    }

    /// Removes every entry without a mark (CCH-7.3, CCH-10.3).
    pub(crate) fn empty(&self) {
        let removed = self.state().groups.detach(|_| true);
        self.observe_removed(Evicted::Purge, removed);
    }

    /// Takes note that every mark written before `began` is known.
    pub(crate) fn marks_read(&self, began: MonotonicInstant) {
        self.state().rules.marks_read(began);
    }

    /// The marks known: the number of the last, if they were read, and how many count (CCH-7.4a).
    pub(crate) fn marks(&self) -> (Option<u64>, u64) {
        let state = self.state();
        (state.rules.known_mark(), state.rules.counted_marks())
    }

    /// Removes the entries if the marks are no longer known (CCH-7.3).
    pub(crate) fn check_age(&self) {
        let known = self.state().knowledge(self.clock.now_monotonic());
        self.observe_removed(Evicted::Purge, known.err().unwrap_or(0));
    }

    /// Those of `named` whose withdrawal is not known yet.
    pub(crate) fn unknown(&self, named: &[ManifestId]) -> Vec<ManifestId> {
        self.state().rules.unknown(named)
    }

    /// Withdraws `manifest_id`, which introduced `introduced` (CCH-6.3).
    pub(crate) fn withdraw(
        &self,
        manifest_id: ManifestId,
        introduced: Vec<DataVersion>,
    ) -> Withdrawal {
        let introduced: HashSet<DataVersion> = introduced.into_iter().collect();
        let removed = {
            let mut state = self.state();
            let removed = state.groups.detach(|own| any_of(own, &introduced));
            state.rules.withdraw(manifest_id.clone(), introduced);
            removed
        };
        self.observe_removed(Evicted::Withdrawn, removed);
        Withdrawal {
            manifest_id,
            removed,
        }
    }

    /// Takes note that the publications withdrawn before `began` are known, and are `named`.
    pub(crate) fn withdrawals_read(&self, began: MonotonicInstant, named: &[ManifestId]) {
        self.state().rules.withdrawals_read(began, named);
    }

    /// Takes `bytes`, evicting entries while they do not fit; `None` when they do not fit after
    /// eviction (CCH-2.1a).
    pub(crate) fn reserve(&self, bytes: u64) -> Option<Reservation> {
        if let Some(reservation) = self.budget.reserve(bytes) {
            return Some(reservation);
        }
        if bytes > self.budget.maximum() {
            return None;
        }
        let (mut space, mut version) = (0, 0);
        let (reservation, entries) = {
            let mut state = self.state();
            if state.kept.expire(self.clock.now_utc()) {
                state.place_again();
            }
            let reservation = loop {
                if let Some(reservation) = self.budget.reserve(bytes) {
                    break Some(reservation);
                }
                if state.tidy_one(drop) {
                    continue;
                }
                match state.evict() {
                    Some(true) => version += 1,
                    Some(false) => space += 1,
                    None => break None,
                }
            };
            (reservation, state.groups.entries())
        };
        if space + version > 0 {
            metrics::evicted(Tier::Memory, Evicted::Space, space);
            metrics::evicted(Tier::Memory, Evicted::Version, version);
            self.observe(entries);
        }
        reservation
    }

    /// Counts the `removed` entries that left for `reason`, if any.
    fn observe_removed(&self, reason: Evicted, removed: u64) {
        if removed > 0 {
            metrics::evicted(Tier::Memory, reason, removed);
            self.observe(self.entries());
        }
    }

    fn observe(&self, entries: usize) {
        let entries = u64::try_from(entries).unwrap_or(u64::MAX);
        metrics::size(Tier::Memory, entries, self.bytes());
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::Timestamp;
    use accipiter_ports::{
        CachePartition, CatalogDocuments, DataVersion, ManifestId, PublicationManifest,
        ResultFacts, TestClock, UtcTimestamp,
    };

    use super::*;
    use crate::entries::Slot;

    /// A publication adopted `hour` hours after the epoch and readable for two.
    fn publication(hour: i128) -> AdoptedPublication {
        let at = |hour: i128| UtcTimestamp::from_unix_nanoseconds(hour * 3_600_000_000_000);
        let manifest = PublicationManifest {
            published_at: Timestamp::try_from("2026-11-28T06:00:00Z".to_owned()).unwrap(),
            readable_until: at(hour + 2),
            tables: Vec::new(),
        };
        let id = ManifestId::new(&format!("{:032x}", hour + 1)).unwrap();
        AdoptedPublication::new(id, at(hour), CatalogDocuments::new(Vec::new(), Vec::new()))
            .with_manifest(manifest)
    }

    #[test]
    fn cch_3_1_the_publications_past_their_window_are_forgotten_with_room_to_spare() {
        let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
        let memory = Memory::new(
            ByteSize::new(100),
            Arc::clone(&clock) as _,
            Rules::default(),
        );
        for hour in 0..50 {
            memory.pinned(&publication(hour));
            assert!(memory.state().kept.publications() <= 2, "hour {hour}");
            clock.advance(std::time::Duration::from_hours(1));
        }
    }

    /// The entry of the table `sales`, whose rows have nothing.
    fn entry(memory: &Memory) -> Entry {
        let facts = ResultFacts {
            rows: 1,
            bytes: 8,
            fingerprint: "fp".to_owned(),
            computed_at: UtcTimestamp::from_unix_nanoseconds(1),
            plan_hash: "plan".to_owned(),
        };
        let version = DataVersion {
            table: "sales".to_owned(),
            token: "7".to_owned(),
        };
        Entry {
            result: Arc::new(CachedResult {
                facts,
                batches: Vec::new(),
            }),
            versions: [version].into_iter().collect(),
            mark: 0,
            _surroundings: memory.reserve(1).unwrap(),
        }
    }

    // Covers: behavior/cache.md#11
    #[test]
    fn cch_2_5_an_entry_has_nothing_of_who_computed_it() {
        let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
        let memory = Memory::new(ByteSize::new(100), clock, Rules::default());
        let key = ResultKey {
            partition: CachePartition {
                dialect: "test".to_owned(),
                engine_version: "1".to_owned(),
            },
            key: "k".to_owned(),
        };
        memory.insert(key.clone(), entry(&memory));
        let mut state = memory.state();
        let Slot {
            entry,
            place: _,
            group: _,
        } = state.entries.remove(&key).unwrap();
        // Every member of an entry is named here: a new one does not compile until it is looked
        // at.
        let Entry {
            result,
            versions,
            mark: 0,
            _surroundings: _,
        } = entry
        else {
            panic!("the mark given");
        };
        let CachedResult { facts, batches } = Arc::unwrap_or_clone(result);
        let ResultFacts {
            rows,
            bytes,
            fingerprint,
            computed_at: _,
            plan_hash,
        } = facts;
        assert_eq!((rows, bytes, batches.len()), (1, 8, 0));
        assert_eq!((fingerprint.as_str(), plan_hash.as_str()), ("fp", "plan"));
        let [DataVersion { table, token }] = versions.as_slice() else {
            panic!("one version");
        };
        assert_eq!((table.as_str(), token.as_str()), ("sales", "7"));
    }
}
