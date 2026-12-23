//! How often the queries asked for each metric and field, without identities (DIS-4.4 to
//! DIS-4.4b).
//!
//! Each replica counts in memory what it serves and writes one object for each day in the work
//! place. From one hour after midnight UTC it adds up the 30 days before that midnight and keeps
//! the table until the next one, together with the table of the day before, so that the pages of a
//! search keep one order. A search only reads the tables in memory: neither the store nor the
//! audit log.

mod counts;
mod objects;
mod table;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{Clock, MonotonicInstant, StoreError, UsageCounter, UtcDay, WorkStore};

use counts::UseCounts;
use table::Tables;
pub use table::UsageTable;

/// How many days a table adds up **[Default]** (DIS-4.4a).
const DAYS: i64 = 30;

/// How long after midnight UTC the days before it are added up, so that every replica has
/// written its last one (DIS-4.4a).
const SUM_AFTER: Duration = Duration::from_secs(3_600);

/// How long after a failed reading of the store the next one starts.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// The days that ended and are not written yet, at most: the older ones are given up, because a
/// lost count is accepted (DIS-4.4a).
const MAX_ENDED_DAYS: usize = 2;

/// The counts of one day.
type Day = (UtcDay, Arc<UseCounts>);

/// The usage of the metrics and fields, over the work place `W` (DIS-4.4a).
pub struct Usage<W> {
    work: W,
    clock: Arc<dyn Clock>,
    /// The start of this replica, which names its objects.
    replica: String,
    counted: Mutex<Counted>,
    tables: Mutex<Tables>,
    failed_at: Mutex<Option<MonotonicInstant>>,
}

/// What this replica counted and did not write yet.
struct Counted {
    today: Day,
    ended: Vec<Day>,
}

impl Counted {
    /// Starts the day `day` if it is later than the one being counted, which then ended. A clock
    /// that goes back keeps counting in the same day.
    fn roll(&mut self, day: UtcDay) {
        if day <= self.today.0 {
            return;
        }
        let ended = std::mem::replace(&mut self.today, (day, Arc::default()));
        if !ended.1.is_empty() {
            self.ended.push(ended);
        }
        let given_up = self.ended.len().saturating_sub(MAX_ENDED_DAYS);
        self.ended.drain(..given_up);
    }
}

/// The tables of usage that a search reads, in memory only (DIS-4.4a).
pub trait UsageTables: Send + Sync {
    /// The table that orders a search now: that of today, or that of the day before until today's
    /// is added up. Without either, an empty one (DIS-4.4a).
    fn table(&self) -> Arc<UsageTable>;

    /// The table whose SHA-256 is `digest`, which ordered the first page of a search; `None` when
    /// this replica does not hold it, today's or that of the day before (DIS-4.4b).
    fn table_of(&self, digest: &[u8; 32]) -> Option<Arc<UsageTable>>;
}

impl<W: WorkStore> UsageTables for Usage<W> {
    fn table(&self) -> Arc<UsageTable> {
        held(&self.tables).current(self.table_day())
    }

    fn table_of(&self, digest: &[u8; 32]) -> Option<Arc<UsageTable>> {
        held(&self.tables).of_digest(digest, self.table_day())
    }
}

impl<W: WorkStore> Usage<W> {
    /// The usage counted by the replica whose start is `replica`, a text no other start has, over
    /// the work place `work`. It has no table until [`Self::advance`] adds one up.
    #[must_use]
    pub fn new(work: W, clock: Arc<dyn Clock>, replica: String) -> Self {
        let today = (UtcDay::of(clock.now_utc()), Arc::default());
        Self {
            work,
            clock,
            replica,
            counted: Mutex::new(Counted {
                today,
                ended: Vec::new(),
            }),
            tables: Mutex::default(),
            failed_at: Mutex::default(),
        }
    }

    /// Does what is due: writes the days that ended, and adds up the table of today. The program
    /// calls it in the background every few seconds; no request waits for it.
    pub async fn advance(&self) {
        self.write_ended().await;
        let day = self.table_day();
        if held(&self.tables).has(day) || !self.may_read() {
            return;
        }
        match objects::sum(&self.work, day.plus(-DAYS), day).await {
            Ok(counts) => {
                held(&self.tables).add(day, UsageTable::of(counts));
                objects::delete_before(&self.work, day.plus(-DAYS)).await;
            }
            Err(StoreError::Full | StoreError::Unavailable) => {
                *held(&self.failed_at) = Some(self.clock.now_monotonic());
            }
        }
    }

    /// Writes what is counted so far, at an orderly stop (DIS-4.4a). What a replica counts after
    /// it is lost.
    pub async fn stop(&self) {
        self.write_ended().await;
        let (day, counts) = held(&self.counted).today.clone();
        if !counts.is_empty() {
            let _ = objects::write(&self.work, day, &self.replica, &counts).await;
        }
    }

    /// Writes the days that ended. One that cannot be written stays for the next call.
    async fn write_ended(&self) {
        let ended = {
            let mut counted = held(&self.counted);
            counted.roll(UtcDay::of(self.clock.now_utc()));
            counted.ended.clone()
        };
        for (day, counts) in ended {
            let written = objects::write(&self.work, day, &self.replica, &counts).await;
            if written.is_ok() {
                held(&self.counted).ended.retain(|(kept, _)| *kept != day);
            }
        }
    }

    /// The day whose table is in use now: it starts one hour after midnight UTC.
    fn table_day(&self) -> UtcDay {
        let now = self.clock.now_utc();
        let today = UtcDay::of(now);
        let since_midnight = now.unix_nanoseconds() - today.start().unix_nanoseconds();
        if since_midnight < i128::try_from(SUM_AFTER.as_nanos()).unwrap_or(i128::MAX) {
            today.plus(-1)
        } else {
            today
        }
    }

    /// Whether the store may be read now, some time after a reading that failed.
    fn may_read(&self) -> bool {
        let now = self.clock.now_monotonic();
        held(&self.failed_at).is_none_or(|failed| now.duration_since(failed) >= RETRY_AFTER)
    }
}

impl<W: WorkStore> UsageCounter for Usage<W> {
    fn count(&self, metrics: &[String], dimensions: &[String]) {
        let day = UtcDay::of(self.clock.now_utc());
        let mut counted = held(&self.counted);
        counted.roll(day);
        Arc::make_mut(&mut counted.today.1).count(metrics, dimensions);
    }
}

/// `value`, locked. No lock is held while the store is waited for.
fn held<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
