//! The `jti` of the `DPoP` proofs already accepted, in memory, per replica (IDN-10.5, OPS-3).

use std::collections::BTreeMap;
use std::sync::Mutex;

use aws_lc_rs::digest::{SHA256, digest};

/// Entries kept before the list forgets every entry whose window has passed.
const ENTRIES_BEFORE_SWEEP: usize = 4096;

/// The SHA-256 of a `jti`: every entry has the same size, whatever the length of the `jti`.
type ProofId = [u8; 32];

/// The proofs already used, each with the instant, in Unix nanoseconds, after which it is
/// forgotten.
#[derive(Debug, Default)]
pub(crate) struct ReplayList {
    used: Mutex<BTreeMap<ProofId, i128>>,
}

impl ReplayList {
    /// An empty list.
    pub(crate) const fn new() -> Self {
        Self {
            used: Mutex::new(BTreeMap::new()),
        }
    }

    /// Records the proof `id` until `forget_after`, and answers whether it was not used before
    /// within its window. At `now`, an entry whose `forget_after` is earlier is forgotten. A list
    /// that cannot be read answers `false`: the proof is rejected (IDN-1.3).
    pub(crate) fn first_use(&self, id: &str, forget_after: i128, now: i128) -> bool {
        let Ok(mut used) = self.used.lock() else {
            return false;
        };
        if used.len() >= ENTRIES_BEFORE_SWEEP {
            used.retain(|_, until| *until >= now);
        }
        let Ok(key) = ProofId::try_from(digest(&SHA256, id.as_bytes()).as_ref()) else {
            return false;
        };
        if used.get(&key).is_some_and(|until| *until >= now) {
            return false;
        }
        used.insert(key, forget_after);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idn_10_5_a_jti_is_refused_within_its_window_and_accepted_after() {
        let list = ReplayList::new();
        assert!(list.first_use("proof-1", 60, 0));
        assert!(!list.first_use("proof-1", 90, 30));
        assert!(!list.first_use("proof-1", 120, 60));
        assert!(list.first_use("proof-1", 121, 61));
        assert!(list.first_use("proof-2", 121, 61));
    }

    #[test]
    fn idn_10_5_passed_entries_are_swept() {
        let list = ReplayList::new();
        for index in 0..ENTRIES_BEFORE_SWEEP {
            assert!(list.first_use(&index.to_string(), 10, 0));
        }
        assert!(list.first_use("late", 100, 50));
        assert_eq!(list.used.lock().unwrap().len(), 1);
    }
}
