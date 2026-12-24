//! The memory tier of a replica (CCH-3.1): its entries, the order in which they leave and the
//! counter of what they take. It lives only in the memory of the process and is never written to
//! disk (CCH-4.5).
//!
//! The lock is held only to look at or change the entries: never while a result is copied,
//! delivered or awaited.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_ports::{AdoptedPublication, ByteSize, CachedResult, Clock, DataVersions, ResultKey};

use crate::budget::{Budget, Reservation};
use crate::kept::KeptVersions;
use crate::metrics::{self, Evicted, Tier};

/// A stored result, and the versions it was computed from (CCH-2.4).
#[derive(Debug)]
pub(crate) struct Entry {
    /// The result.
    pub(crate) result: Arc<CachedResult>,
    /// Its list of versions (CCH-2.4c).
    pub(crate) versions: DataVersions,
    /// The memory of what surrounds its batches, held only to be given back with the entry.
    pub(crate) _surroundings: Reservation,
}

impl Entry {
    /// Whether a delivery still holds the result or one of its batches, such as that of the
    /// request that computed it. Its memory would not be given back if it left (CCH-5.3).
    fn is_delivered(&self) -> bool {
        let batches = &self.result.batches;
        Arc::strong_count(&self.result) > 1 || batches.iter().any(|batch| batch.hold.is_shared())
    }
}

/// The place of an entry in the order of eviction: the least leaves first (CCH-5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    /// Whether kept publications have all its versions.
    kept: bool,
    /// When it was last used, as the number of the use.
    used: u64,
}

#[derive(Debug)]
struct Slot {
    entry: Entry,
    place: Place,
}

/// The entries and their order: each key of `entries` is once in `order`.
#[derive(Debug, Default)]
struct State {
    entries: HashMap<Arc<ResultKey>, Slot>,
    order: BTreeMap<Place, Arc<ResultKey>>,
    uses: u64,
    kept: KeptVersions,
}

/// The memory tier.
pub(crate) struct Memory {
    budget: Arc<Budget>,
    state: Mutex<State>,
    clock: Arc<dyn Clock>,
}

impl Memory {
    /// An empty tier of at most `maximum` bytes, whose kept publications expire by `clock`.
    pub(crate) fn new(maximum: ByteSize, clock: Arc<dyn Clock>) -> Self {
        Self {
            budget: Arc::new(Budget::new(maximum)),
            state: Mutex::default(),
            clock,
        }
    }

    /// The entries.
    pub(crate) fn entries(&self) -> usize {
        self.state().entries.len()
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

    /// The result under `key`, which is now the last used.
    pub(crate) fn find(&self, key: &ResultKey) -> Option<Arc<CachedResult>> {
        self.state().find(key)
    }

    /// Stores `entry` under `key`; an entry that is already there stays.
    pub(crate) fn insert(&self, key: ResultKey, entry: Entry) {
        let entries = {
            let mut state = self.state();
            state.insert(Arc::new(key), entry);
            state.entries.len()
        };
        self.observe(entries);
    }

    /// Removes every entry.
    pub(crate) fn clear(&self) {
        let removed = {
            let mut state = self.state();
            state.order.clear();
            std::mem::take(&mut state.entries)
        };
        drop(removed);
        self.observe(0);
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
                match state.evict() {
                    Some(Evicted::Space) => space += 1,
                    Some(Evicted::Version) => version += 1,
                    None => break None,
                }
            };
            (reservation, state.entries.len())
        };
        if space + version > 0 {
            metrics::evicted(Tier::Memory, Evicted::Space, space);
            metrics::evicted(Tier::Memory, Evicted::Version, version);
            self.observe(entries);
        }
        reservation
    }

    fn observe(&self, entries: usize) {
        let entries = u64::try_from(entries).unwrap_or(u64::MAX);
        metrics::size(Tier::Memory, entries, self.bytes());
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn next_use(&mut self) -> u64 {
        self.uses += 1;
        self.uses
    }

    fn find(&mut self, key: &ResultKey) -> Option<Arc<CachedResult>> {
        let used = self.next_use();
        let slot = self.entries.get_mut(key)?;
        let place = Place { used, ..slot.place };
        if let Some(key) = self.order.remove(&slot.place) {
            self.order.insert(place, key);
        }
        slot.place = place;
        Some(Arc::clone(&slot.entry.result))
    }

    fn insert(&mut self, key: Arc<ResultKey>, entry: Entry) {
        if self.entries.contains_key(&key) {
            return;
        }
        let place = Place {
            kept: self.kept.have(&entry.versions),
            used: self.next_use(),
        };
        self.order.insert(place, Arc::clone(&key));
        self.entries.insert(key, Slot { entry, place });
    }

    /// Removes the first entry of the order that no delivery holds (CCH-5.3); why it left, or
    /// `None` when there is none.
    fn evict(&mut self) -> Option<Evicted> {
        let (place, key) = self.order.iter().find(|(_, key)| {
            let slot = self.entries.get(*key);
            slot.is_none_or(|slot| !slot.entry.is_delivered())
        })?;
        let (place, key) = (*place, Arc::clone(key));
        self.order.remove(&place);
        self.entries.remove(&key);
        Some(if place.kept {
            Evicted::Space
        } else {
            Evicted::Version
        })
    }

    /// Places every entry again, once the versions of the kept publications changed.
    fn place_again(&mut self) {
        self.order.clear();
        for (key, slot) in &mut self.entries {
            slot.place.kept = self.kept.have(&slot.entry.versions);
            self.order.insert(slot.place, Arc::clone(key));
        }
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
        let memory = Memory::new(ByteSize::new(100), Arc::clone(&clock) as _);
        for hour in 0..50 {
            memory.pinned(&publication(hour));
            assert!(memory.state().kept.publications() <= 2, "hour {hour}");
            clock.advance(std::time::Duration::from_hours(1));
        }
    }

    // Covers: behavior/cache.md#11
    #[test]
    fn cch_2_5_an_entry_has_nothing_of_who_computed_it() {
        let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
        let memory = Memory::new(ByteSize::new(100), clock);
        let result = CachedResult {
            facts: ResultFacts {
                rows: 1,
                bytes: 8,
                fingerprint: "fp".to_owned(),
                computed_at: UtcTimestamp::from_unix_nanoseconds(1),
                plan_hash: "plan".to_owned(),
            },
            batches: Vec::new(),
        };
        let key = ResultKey {
            partition: CachePartition {
                dialect: "test".to_owned(),
                engine_version: "1".to_owned(),
            },
            key: "k".to_owned(),
        };
        let version = DataVersion {
            table: "sales".to_owned(),
            token: "7".to_owned(),
        };
        let entry = Entry {
            result: Arc::new(result),
            versions: [version].into_iter().collect(),
            _surroundings: memory.reserve(1).unwrap(),
        };
        memory.insert(key.clone(), entry);
        let mut state = memory.state();
        let Slot { entry, place: _ } = state.entries.remove(&key).unwrap();
        // Every member of an entry is named here: a new one does not compile until it is looked
        // at.
        let Entry {
            result,
            versions,
            _surroundings: _,
        } = entry;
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
