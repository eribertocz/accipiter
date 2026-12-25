//! What each replica counted of each day, in memory (LIM-4.4a).

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_ports::UtcDay;

/// The milliseconds of each owner digest in each lane.
pub type Counts = BTreeMap<String, BTreeMap<String, u64>>;

/// The counts of today, and those of the day before that are not written yet.
#[derive(Default)]
pub struct Ledger(BTreeMap<UtcDay, Day>);

/// The counts of one day.
#[derive(Default)]
struct Day {
    /// Those of this replica, by lane and owner digest.
    own: BTreeMap<String, BTreeMap<String, Duration>>,
    /// How many times this replica added.
    additions: u64,
    /// How many of those additions its object holds.
    written: u64,
    /// Those of the other replicas, by the start that names their object.
    others: BTreeMap<String, Counts>,
}

/// What this replica counted of one day, to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Every count of the day.
    pub counts: Counts,
    /// The additions they hold.
    additions: u64,
}

impl Ledger {
    /// Adds `spent` to the user `digest` in `lane`, on `day`.
    pub fn add(&mut self, day: UtcDay, lane: &str, digest: String, spent: Duration) {
        let day = self.0.entry(day).or_default();
        let users = day.own.entry(lane.to_owned()).or_default();
        let count = users.entry(digest).or_default();
        *count = count.saturating_add(spent);
        day.additions = day.additions.saturating_add(1);
    }

    /// The time of the user `digest` in `lane` on `day`, in every replica.
    pub fn total(&self, day: UtcDay, lane: &str, digest: &str) -> Duration {
        let Some(day) = self.0.get(&day) else {
            return Duration::ZERO;
        };
        let own = day.own.get(lane).and_then(|users| users.get(digest));
        let others = day.others.values();
        let others = others.filter_map(|counts| counts.get(lane)?.get(digest));
        others.fold(own.copied().unwrap_or_default(), |total, milliseconds| {
            total.saturating_add(Duration::from_millis(*milliseconds))
        })
    }

    /// The days with something of this replica that its object does not hold.
    pub fn unwritten(&self) -> Vec<UtcDay> {
        let days = self.0.iter();
        let new = days.filter(|(_, day)| day.additions > day.written);
        new.map(|(day, _)| *day).collect()
    }

    /// What this replica counted of `day` so far.
    pub fn snapshot(&self, day: UtcDay) -> Snapshot {
        let empty = Day::default();
        let day = self.0.get(&day).unwrap_or(&empty);
        let users = |users: &BTreeMap<String, Duration>| {
            let users = users.iter();
            users
                .map(|(digest, spent)| (digest.clone(), milliseconds(*spent)))
                .collect()
        };
        let lanes = day.own.iter();
        Snapshot {
            counts: lanes
                .map(|(lane, counted)| (lane.clone(), users(counted)))
                .collect(),
            additions: day.additions,
        }
    }

    /// The object of this replica for `day` holds `snapshot`.
    pub fn wrote(&mut self, day: UtcDay, snapshot: &Snapshot) {
        if let Some(day) = self.0.get_mut(&day) {
            day.written = day.written.max(snapshot.additions);
        }
    }

    /// The object of `replica` for `day` holds `counts`.
    pub fn read(&mut self, day: UtcDay, replica: String, counts: Counts) {
        let day = self.0.entry(day).or_default();
        day.others.insert(replica, counts);
    }

    /// Forgets the days before `first`.
    pub fn forget_before(&mut self, first: UtcDay) {
        self.0 = self.0.split_off(&first);
    }
}

/// The whole milliseconds of `spent`.
fn milliseconds(spent: Duration) -> u64 {
    u64::try_from(spent.as_millis()).unwrap_or(u64::MAX)
}
