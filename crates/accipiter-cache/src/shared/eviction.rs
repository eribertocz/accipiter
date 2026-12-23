//! What a pass removes, decided from a listing alone (CCH-5.2, CCH-5.4, CCH-5.4a).

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use accipiter_ports::{DatedEntry, ObjectKey, UtcTimestamp};

use super::SharedSettings;
use super::name::folder_of;
use crate::metrics::Evicted;

/// The most entries one pass removes **[Default]**.
pub(super) const MAX_REMOVED: usize = 20_000;

/// How long a folder nobody writes to is kept **[Default]**.
const UNUSED_FOLDER: Duration = Duration::from_hours(7 * 24);

/// How long the objects of a pass are kept.
const PASS_OBJECTS: Duration = Duration::from_hours(24);

/// The part of the cap that remains after a pass, in hundredths.
const REMAINING: u64 = 90;

/// The entries of a listing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Total {
    pub(super) entries: u64,
    pub(super) bytes: u64,
}

impl Total {
    pub(super) const fn add(&mut self, size: u64) {
        self.entries += 1;
        self.bytes = self.bytes.saturating_add(size);
    }

    pub(super) const fn remove(&mut self, size: u64) {
        self.entries = self.entries.saturating_sub(1);
        self.bytes = self.bytes.saturating_sub(size);
    }

    /// Whether it is at most what remains after a pass.
    const fn is_within(self, settings: &SharedSettings) -> bool {
        self.entries <= settings.max_entries / 100 * REMAINING
            && self.bytes <= settings.max_bytes.bytes() / 100 * REMAINING
    }
}

/// An object to remove, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Removal {
    pub(super) key: ObjectKey,
    pub(super) size: u64,
    /// `None` for an object of a pass, which is not an entry.
    pub(super) reason: Option<Evicted>,
}

/// What a pass does with a listing.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// What the tier holds before the pass.
    pub(super) total: Total,
    /// What is removed, in this order.
    pub(super) removals: Vec<Removal>,
}

/// What the pass of `now` removes of `listed`, which has the entries and, under `passes`, the
/// objects of the passes: first the folders nobody writes to, except those that end
/// as one of `own`; then, until the tier is within its cap, the entries written longest ago.
pub(super) fn plan(
    listed: Vec<DatedEntry>,
    passes: &ObjectKey,
    own: &[String],
    settings: &SharedSettings,
    now: UtcTimestamp,
) -> Plan {
    let (of_passes, entries): (Vec<_>, Vec<_>) = listed
        .into_iter()
        .partition(|object| object.key.is_under(passes));
    let mut total = Total::default();
    for entry in &entries {
        total.add(entry.size);
    }
    let unused = unused_folders(&entries, own, now);
    let (unused, mut used): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|entry| unused.contains(folder_of(&entry.key)));
    // Two entries written at once leave in the order of their names, on every platform.
    used.sort_unstable_by(|left, right| {
        (left.written_at, &left.key).cmp(&(right.written_at, &right.key))
    });
    let mut remaining = total;
    let mut removals = Vec::new();
    let unused = unused.into_iter().map(|entry| (entry, Evicted::Version));
    for (entry, reason) in unused.chain(used.into_iter().map(|entry| (entry, Evicted::Space))) {
        let enough = reason == Evicted::Space && remaining.is_within(settings);
        if enough || removals.len() == MAX_REMOVED {
            break;
        }
        remaining.remove(entry.size);
        removals.push(Removal {
            key: entry.key,
            size: entry.size,
            reason: Some(reason),
        });
    }
    let old = of_passes
        .into_iter()
        .filter(|object| is_older(object.written_at, PASS_OBJECTS, now));
    removals.extend(old.map(|object| Removal {
        key: object.key,
        size: object.size,
        reason: None,
    }));
    Plan { total, removals }
}

/// The folders of `entries` where nothing was written lately, except those that end as one of
/// `own`.
fn unused_folders(entries: &[DatedEntry], own: &[String], now: UtcTimestamp) -> HashSet<String> {
    let mut last: HashMap<&str, UtcTimestamp> = HashMap::new();
    for entry in entries {
        let written = last
            .entry(folder_of(&entry.key))
            .or_insert(entry.written_at);
        *written = (*written).max(entry.written_at);
    }
    let unused = last.into_iter().filter(|(folder, written)| {
        is_older(*written, UNUSED_FOLDER, now) && !own.iter().any(|end| folder.ends_with(end))
    });
    unused.map(|(folder, _)| folder.to_owned()).collect()
}

/// Whether `instant` is more than `age` before `now`.
fn is_older(instant: UtcTimestamp, age: Duration, now: UtcTimestamp) -> bool {
    let passed = now.unix_nanoseconds() - instant.unix_nanoseconds();
    u128::try_from(passed).is_ok_and(|passed| passed > age.as_nanos())
}
