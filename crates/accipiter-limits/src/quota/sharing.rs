//! How the replicas share their counts through the work place: each writes one object of its own a
//! day and reads those of the others (LIM-4.4a).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_ports::{ConditionalWrite, ObjectKey, StoreError, UtcDay, Version, WorkStore};

use super::{DailyQuota, objects};

/// How long the objects of a day stay after it, in days (LIM-4.4a).
const KEPT_DAYS: i64 = 2;

/// How many times one writing starts again because the object changed under it: only a write of
/// this replica whose answer was lost changes it.
const ATTEMPTS: usize = 3;

/// The counts of a replica, shared with the others over the work place `W`.
pub struct QuotaSharing<W> {
    work: W,
    quota: Arc<DailyQuota>,
    /// The start of this replica, `chain_id`, which names its objects (AUD-3.5).
    replica: String,
    /// The version of each object of this replica, as last known.
    versions: Mutex<BTreeMap<UtcDay, Version>>,
    /// The keys whose failure the technical log already told: once until they work again.
    told: Mutex<BTreeSet<ObjectKey>>,
}

impl<W: WorkStore> QuotaSharing<W> {
    /// Shares what `quota` counts in the replica whose start is `replica`, a text no other start
    /// has, over the work place `work`.
    #[must_use]
    pub fn new(work: W, quota: Arc<DailyQuota>, replica: String) -> Self {
        Self {
            work,
            quota,
            replica,
            versions: Mutex::default(),
            told: Mutex::default(),
        }
    }

    /// Writes what this replica counted since the last time, reads what the others wrote of today
    /// and deletes the objects of two days ago. The program calls it before it is ready and then
    /// every 30 seconds; no request waits for it.
    pub async fn advance(&self) {
        let today = self.quota.today();
        self.write().await;
        self.read(today).await;
        self.quota.ledger().forget_before(today.plus(-1));
        held(&self.versions).retain(|day, _| *day >= today.plus(-1));
    }

    /// Writes what this replica counted since the last time: also at an orderly stop, once no
    /// request is in progress (ADM-10.3). A day that cannot be written stays for the next time.
    pub async fn write(&self) {
        let days = self.quota.ledger().unwritten();
        for day in days {
            let Some(key) = objects::key(day, &self.replica) else {
                continue;
            };
            match self.write_day(day, &key).await {
                Ok(()) => self.works(&key),
                Err(_) => self.fails(&key, "not_written"),
            }
        }
    }

    /// Writes the counts of `day` at `key`. They are taken after the version of the object they
    /// replace, so an object never goes back to older counts.
    async fn write_day(&self, day: UtcDay, key: &ObjectKey) -> Result<(), StoreError> {
        for _ in 0..ATTEMPTS {
            let known = held(&self.versions).get(&day).cloned();
            let counted = self.quota.ledger().snapshot(day);
            let bytes = objects::document(&counted.counts).ok_or(StoreError::Unavailable)?;
            let written = match &known {
                Some(version) => self.work.update(key, bytes, version).await?,
                None => self.work.create(key, bytes).await?,
            };
            if let ConditionalWrite::Written(version) = written {
                held(&self.versions).insert(day, version);
                self.quota.ledger().wrote(day, &counted);
                return Ok(());
            }
            let there = self.work.read(key).await?;
            let mut versions = held(&self.versions);
            match there {
                Some(object) => versions.insert(day, object.version),
                None => versions.remove(&day),
            };
        }
        Err(StoreError::Unavailable)
    }

    /// Reads the counts of the other replicas for `today`, and deletes those of the days that
    /// ended two days ago or before. What cannot be read leaves what was read of it before.
    async fn read(&self, today: UtcDay) {
        let Some(folder) = objects::folder() else {
            return;
        };
        let Ok(entries) = self.work.list(Some(&folder)).await else {
            return self.fails(&folder, "not_read");
        };
        self.works(&folder);
        for key in entries.into_iter().map(|entry| entry.key) {
            let Some((day, replica)) = objects::day_and_replica(&key) else {
                continue;
            };
            if day <= today.plus(-KEPT_DAYS) {
                // One that stays is deleted the next time (OPS-2.5).
                let _ = self.work.delete(&key).await;
                held(&self.told).remove(&key);
            } else if day == today && replica != self.replica {
                self.read_other(day, replica, &key).await;
            }
        }
    }

    /// Reads the counts of `replica` for `day`, at `key`.
    async fn read_other(&self, day: UtcDay, replica: &str, key: &ObjectKey) {
        let object = match self.work.read(key).await {
            Ok(Some(object)) => object,
            Ok(None) => return,
            Err(_) => return self.fails(key, "not_read"),
        };
        let Some(counts) = objects::read(&object.bytes) else {
            return self.fails(key, "malformed");
        };
        self.quota.ledger().read(day, replica.to_owned(), counts);
        self.works(key);
    }

    /// Tells the technical log that `key` fails, unless it already knows. The key names a day and
    /// a replica, never a user.
    fn fails(&self, key: &ObjectKey, reason: &'static str) {
        if held(&self.told).insert(key.clone()) {
            tracing::warn!(
                object = key.as_str(),
                reason,
                "a count of the daily quota is left out"
            );
        }
    }

    fn works(&self, key: &ObjectKey) {
        held(&self.told).remove(key);
    }
}

/// `value`, locked. No lock is held while the store is waited for.
fn held<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
