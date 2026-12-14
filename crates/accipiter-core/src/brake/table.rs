//! The bounded table of recent failures per network origin (IDN-11.7).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use accipiter_ports::MonotonicInstant;

use super::origin::NetworkOrigin;

/// The recent failures of each origin, with at most `capacity` origins.
///
/// The most recent counted failure of each origin is kept apart from its failures in the window,
/// which can all leave it. A third index orders the origins by their most recent counted failure, so that the origin to
/// forget when the table is full is found without a sweep of the table.
#[derive(Debug)]
pub(super) struct FailureTable {
    capacity: usize,
    failures: BTreeMap<NetworkOrigin, VecDeque<MonotonicInstant>>,
    latest_failure: BTreeMap<NetworkOrigin, MonotonicInstant>,
    by_latest_failure: BTreeSet<(MonotonicInstant, NetworkOrigin)>,
}

impl FailureTable {
    /// An empty table that keeps at most `capacity` origins.
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            failures: BTreeMap::new(),
            latest_failure: BTreeMap::new(),
            by_latest_failure: BTreeSet::new(),
        }
    }

    /// The failures of `origin`, oldest first, if it is kept.
    pub(super) fn failures_mut(
        &mut self,
        origin: NetworkOrigin,
    ) -> Option<&mut VecDeque<MonotonicInstant>> {
        self.failures.get_mut(&origin)
    }

    /// Adds a failure of `origin` at `now`, which is not earlier than any failure already kept,
    /// and returns the failures of `origin`. A new origin in a full table first makes the table
    /// forget the origin whose most recent counted failure is the oldest.
    pub(super) fn push(
        &mut self,
        origin: NetworkOrigin,
        now: MonotonicInstant,
    ) -> &mut VecDeque<MonotonicInstant> {
        match self.latest_failure.get(&origin) {
            Some(latest) => {
                self.by_latest_failure.remove(&(*latest, origin));
            }
            None => self.make_room(),
        }
        self.latest_failure.insert(origin, now);
        self.by_latest_failure.insert((now, origin));
        let recent = self.failures.entry(origin).or_default();
        recent.push_back(now);
        recent
    }

    /// The number of origins kept.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.failures.len()
    }

    /// Forgets the origin whose most recent counted failure is the oldest, while the table is full.
    fn make_room(&mut self) {
        while self.failures.len() >= self.capacity {
            let Some((_, forgotten)) = self.by_latest_failure.pop_first() else {
                return;
            };
            self.failures.remove(&forgotten);
            self.latest_failure.remove(&forgotten);
        }
    }
}
