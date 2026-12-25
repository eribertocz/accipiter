//! The entries that did not verify, or that a purge or a withdrawal covers, and are still in the
//! store because it did not remove them (CCH-4.3, CCH-7.4): each is a miss that nobody reads nor
//! tells again.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use accipiter_ports::ObjectKey;

/// The most entries remembered. Past it the oldest is forgotten, and read again if asked for.
const REMEMBERED: usize = 1_024;

/// The names of the entries, with their sizes, from the oldest.
#[derive(Debug, Default)]
pub(super) struct Unremoved(Mutex<VecDeque<(ObjectKey, u64)>>);

impl Unremoved {
    /// Remembers the entry at `name`, of `size` bytes.
    pub(super) fn remember(&self, name: ObjectKey, size: u64) {
        let mut entries = self.entries();
        if entries.len() == REMEMBERED {
            entries.pop_front();
        }
        entries.push_back((name, size));
    }

    /// The size of the entry at `name`, if it is remembered.
    pub(super) fn size(&self, name: &ObjectKey) -> Option<u64> {
        let entries = self.entries();
        let entry = entries.iter().find(|(known, _)| known == name);
        entry.map(|(_, size)| *size)
    }

    /// Forgets the entry at `name`, which the store removed.
    pub(super) fn forget(&self, name: &ObjectKey) {
        self.entries().retain(|(known, _)| known != name);
    }

    fn entries(&self) -> MutexGuard<'_, VecDeque<(ObjectKey, u64)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cch_4_3_the_entries_remembered_are_bounded_and_the_oldest_leave() {
        let unremoved = Unremoved::default();
        let name = |number: usize| ObjectKey::new(&format!("cache/{number}")).unwrap();
        for number in 0..=REMEMBERED {
            unremoved.remember(name(number), 7);
        }
        assert_eq!(unremoved.size(&name(0)), None);
        assert_eq!(unremoved.size(&name(1)), Some(7));
        assert_eq!(unremoved.size(&name(REMEMBERED)), Some(7));
        unremoved.forget(&name(1));
        assert_eq!(unremoved.size(&name(1)), None);
    }
}
