//! The entries of the memory tier, with their order of eviction (CCH-5.2), their groups by
//! versions and the rules that make them unusable (CCH-6, CCH-7): what the lock of the tier
//! guards.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use accipiter_ports::{CachePartition, CachedResult, DataVersions, MonotonicInstant, ResultKey};

use crate::budget::Reservation;
use crate::groups::{GroupId, Groups};
use crate::kept::KeptVersions;
use crate::rules::{Knowledge, Rules};

/// A stored result, and the versions it was computed from (CCH-2.4).
#[derive(Debug)]
pub(crate) struct Entry {
    /// The result.
    pub(crate) result: Arc<CachedResult>,
    /// Its list of versions (CCH-2.4c).
    pub(crate) versions: DataVersions,
    /// The number of the last mark known when its execution began (CCH-7.4).
    pub(crate) mark: u64,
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
pub(crate) struct Place {
    /// Whether kept publications have all its versions.
    pub(crate) kept: bool,
    /// When it was last used, as the number of the use.
    pub(crate) used: u64,
}

#[derive(Debug)]
pub(crate) struct Slot {
    pub(crate) entry: Entry,
    pub(crate) place: Place,
    pub(crate) group: GroupId,
}

/// The entries and their order: each key of `entries` is once in `order`, and in the group of its
/// versions. The entries of a group that was detached take memory until they are tidied, and
/// cannot be found.
#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) entries: HashMap<Arc<ResultKey>, Slot>,
    order: BTreeMap<Place, Arc<ResultKey>>,
    pub(crate) groups: Groups,
    uses: u64,
    pub(crate) kept: KeptVersions,
    pub(crate) rules: Rules,
    /// The partition of the last result looked up (CCH-10.1).
    pub(crate) partition: Option<CachePartition>,
}

impl State {
    /// No entry, under `rules`.
    pub(crate) fn new(rules: Rules) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }

    /// Removes every entry, which it gives.
    pub(crate) fn clear(&mut self) -> HashMap<Arc<ResultKey>, Slot> {
        self.order.clear();
        self.groups = Groups::default();
        std::mem::take(&mut self.entries)
    }

    fn next_use(&mut self) -> u64 {
        self.uses += 1;
        self.uses
    }

    /// Whether the cache can be used at `now`; otherwise the entries that were removed, because
    /// the marks are not known (CCH-7.3).
    pub(crate) fn knowledge(&mut self, now: MonotonicInstant) -> Result<(), u64> {
        match self.rules.knowledge(now) {
            Knowledge::Enough => Ok(()),
            Knowledge::NoWithdrawals => Err(0),
            Knowledge::NoMarks => Err(self.groups.detach(|_| true)),
        }
    }

    pub(crate) fn find(&mut self, key: &ResultKey) -> Option<Arc<CachedResult>> {
        let used = self.next_use();
        let slot = self.entries.get_mut(key)?;
        if !self.groups.has(slot.group) {
            return None;
        }
        let place = Place { used, ..slot.place };
        if let Some(key) = self.order.remove(&slot.place) {
            self.order.insert(place, key);
        }
        slot.place = place;
        Some(Arc::clone(&slot.entry.result))
    }

    pub(crate) fn insert(&mut self, key: Arc<ResultKey>, entry: Entry) {
        if let Some(present) = self.entries.get(&key) {
            if self.groups.has(present.group) {
                return;
            }
            self.take_out(&key);
        }
        let place = Place {
            kept: self.kept.have(&entry.versions),
            used: self.next_use(),
        };
        let group = self.groups.add(&entry.versions, Arc::clone(&key));
        self.order.insert(place, Arc::clone(&key));
        let slot = Slot {
            entry,
            place,
            group,
        };
        self.entries.insert(key, slot);
    }

    /// Takes the entry of `key` out of the entries and of their order.
    fn take_out(&mut self, key: &ResultKey) -> Option<Slot> {
        let slot = self.entries.remove(key)?;
        self.order.remove(&slot.place);
        Some(slot)
    }

    /// Gives `take` the next entry of a detached group, unless another entry took its place;
    /// whether there was one.
    pub(crate) fn tidy_one(&mut self, take: impl FnOnce(Slot)) -> bool {
        let Some((group, key)) = self.groups.next_detached() else {
            return false;
        };
        let is_same = self
            .entries
            .get(&key)
            .is_some_and(|slot| slot.group == group);
        if is_same && let Some(slot) = self.take_out(&key) {
            take(slot);
        }
        true
    }

    /// Removes the first entry of the order that no delivery holds (CCH-5.3); whether no kept
    /// publication had its versions, or `None` when there is none.
    pub(crate) fn evict(&mut self) -> Option<bool> {
        let (place, key) = self.order.iter().find(|(_, key)| {
            let slot = self.entries.get(*key);
            slot.is_none_or(|slot| !slot.entry.is_delivered())
        })?;
        let (place, key) = (*place, Arc::clone(key));
        if let Some(slot) = self.take_out(&key) {
            self.groups.remove(slot.group, &key);
        }
        Some(!place.kept)
    }

    /// Places every entry again, once the versions of the kept publications changed.
    pub(crate) fn place_again(&mut self) {
        self.order.clear();
        for (key, slot) in &mut self.entries {
            slot.place.kept = self.kept.have(&slot.entry.versions);
            self.order.insert(slot.place, Arc::clone(key));
        }
    }
}
