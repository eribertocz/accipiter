//! The entries of the memory tier by their list of versions. Results of the same tables at the
//! same versions stop being usable together, so a purge or a withdrawal looks at the lists, not at
//! the entries: it costs the same with ten entries and with a hundred thousand (CCH-7.4).
//!
//! A group that is removed is detached whole. Its entries can no longer be found, and their memory
//! is given back later, a few at a time.

use std::collections::{HashMap, HashSet, hash_set};
use std::sync::Arc;

use accipiter_ports::{DataVersions, ResultKey};

/// The number of a group, which is never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct GroupId(u64);

#[derive(Debug)]
struct Group {
    versions: Arc<DataVersions>,
    keys: HashSet<Arc<ResultKey>>,
}

/// The keys of a detached group whose entries still take memory.
#[derive(Debug)]
struct Detached {
    id: GroupId,
    keys: hash_set::IntoIter<Arc<ResultKey>>,
}

/// The groups.
#[derive(Debug, Default)]
pub(crate) struct Groups {
    live: HashMap<GroupId, Group>,
    by_versions: HashMap<Arc<DataVersions>, GroupId>,
    detached: Vec<Detached>,
    created: u64,
    /// The keys of the live groups.
    entries: usize,
}

impl Groups {
    /// The entries that can be found.
    pub(crate) const fn entries(&self) -> usize {
        self.entries
    }

    /// Whether the entries of `id` can be found.
    pub(crate) fn has(&self, id: GroupId) -> bool {
        self.live.contains_key(&id)
    }

    /// Adds `key`, an entry of `versions`; its group.
    pub(crate) fn add(&mut self, versions: &DataVersions, key: Arc<ResultKey>) -> GroupId {
        let id = match self.by_versions.get(versions) {
            Some(id) => *id,
            None => self.create(versions),
        };
        if let Some(group) = self.live.get_mut(&id)
            && group.keys.insert(key)
        {
            self.entries += 1;
        }
        id
    }

    fn create(&mut self, versions: &DataVersions) -> GroupId {
        self.created += 1;
        let id = GroupId(self.created);
        let versions = Arc::new(versions.clone());
        self.by_versions.insert(Arc::clone(&versions), id);
        let keys = HashSet::new();
        self.live.insert(id, Group { versions, keys });
        id
    }

    /// Removes `key`, an entry of `id` that left by itself.
    pub(crate) fn remove(&mut self, id: GroupId, key: &ResultKey) {
        let Some(group) = self.live.get_mut(&id) else {
            return;
        };
        if group.keys.remove(key) {
            self.entries -= 1;
        }
        if group.keys.is_empty()
            && let Some(group) = self.live.remove(&id)
        {
            self.by_versions.remove(&group.versions);
        }
    }

    /// Detaches the groups whose versions `covered` says; how many entries they had.
    pub(crate) fn detach(&mut self, covered: impl Fn(&DataVersions) -> bool) -> u64 {
        let before = self.entries;
        let gone = self
            .live
            .extract_if(|_, group| covered(&group.versions))
            .collect::<Vec<_>>();
        for (id, group) in gone {
            self.by_versions.remove(&group.versions);
            self.entries -= group.keys.len();
            let keys = group.keys.into_iter();
            self.detached.push(Detached { id, keys });
        }
        u64::try_from(before - self.entries).unwrap_or(u64::MAX)
    }

    /// The next entry of a detached group, whose memory can be given back.
    pub(crate) fn next_detached(&mut self) -> Option<(GroupId, Arc<ResultKey>)> {
        while let Some(detached) = self.detached.last_mut() {
            if let Some(key) = detached.keys.next() {
                return Some((detached.id, key));
            }
            self.detached.pop();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use accipiter_ports::{CachePartition, DataVersion};

    use super::*;

    fn key(number: usize) -> Arc<ResultKey> {
        Arc::new(ResultKey {
            partition: CachePartition {
                dialect: "test".to_owned(),
                engine_version: "1".to_owned(),
            },
            key: number.to_string(),
        })
    }

    fn versions(token: usize) -> DataVersions {
        let version = DataVersion {
            table: "sales".to_owned(),
            token: token.to_string(),
        };
        [version].into_iter().collect()
    }

    /// The lists that detaching everything looks at, with `entries` entries of three lists.
    fn looked_at(entries: usize) -> usize {
        let mut groups = Groups::default();
        for number in 0..entries {
            groups.add(&versions(number % 3), key(number));
        }
        assert_eq!(groups.entries(), entries);
        let looked = Cell::new(0);
        let removed = groups.detach(|_| {
            looked.set(looked.get() + 1);
            true
        });
        assert_eq!(removed, u64::try_from(entries).unwrap());
        assert_eq!(groups.entries(), 0);
        looked.get()
    }

    #[test]
    fn cch_7_4_a_purge_costs_the_same_with_ten_entries_and_with_a_hundred_thousand() {
        assert_eq!((looked_at(10), looked_at(100_000)), (3, 3));
    }
}
