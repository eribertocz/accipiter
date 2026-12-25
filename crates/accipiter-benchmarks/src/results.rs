//! What the result cache adds to a request, apart from its execution: a miss looks the key up,
//! copies each batch as it passes and stores the entry (CCH-2.1a); a hit looks the key up and
//! hands the batches on. The time of a whole request, with its execution, is measured by
//! `accipiter-program` over its real components.

use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use accipiter_cache::{CacheSizes, ReplicaCache};
use accipiter_ports::{
    ByteSize, CachePartition, CachedResult, Clock, DataVersion, DataVersions, ResultCache,
    ResultFacts, ResultKey, SystemClock, UtcTimestamp,
};
use arrow::array::{ArrayData, ArrayRef, Float64Array, Int64Array, RecordBatch, StringArray};
use arrow::buffer::Buffer;

/// The rows of one batch.
const BATCH_ROWS: u32 = 1_000;

/// A generated result, and a cache with room for it.
pub struct StoredResults {
    batches: Vec<RecordBatch>,
    cache: ReplicaCache,
    key: ResultKey,
}

impl StoredResults {
    /// A result of `batches` batches of a number, a decimal number and a text.
    #[must_use]
    pub fn of(batches: u32) -> Self {
        let sizes = CacheSizes {
            max_entry: ByteSize::new(64 << 20),
            max_memory: ByteSize::new(256 << 20),
        };
        Self {
            batches: (0..batches).filter_map(batch).collect(),
            cache: ReplicaCache::new(sizes, Arc::new(SystemClock::new())),
            key: ResultKey {
                partition: CachePartition {
                    dialect: "generated".to_owned(),
                    engine_version: "1".to_owned(),
                },
                key: "0".repeat(64),
            },
        }
    }

    /// The rows of the result.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.batches.iter().map(RecordBatch::num_rows).sum()
    }

    /// The time of each of `count` misses, whose result is gathered and stored; `None` when one
    /// is not a miss or is not stored.
    #[must_use]
    pub fn misses(&self, clock: &SystemClock, count: usize) -> Option<Vec<Duration>> {
        let miss = || {
            self.cache.clear();
            let started = clock.now_monotonic();
            if self.find().is_some() {
                return None;
            }
            self.store()?;
            Some(clock.now_monotonic().duration_since(started))
        };
        (0..count).map(|_| miss()).collect()
    }

    /// The time of each of `count` plain copies of the buffers of the batches, one block of memory
    /// for each batch: what a miss is compared with.
    #[must_use]
    pub fn copies(&self, clock: &SystemClock, count: usize) -> Vec<Duration> {
        let copy = || {
            let started = clock.now_monotonic();
            let copied: Vec<Vec<u8>> = self.batches.iter().map(copied).collect();
            let time = clock.now_monotonic().duration_since(started);
            drop(std::hint::black_box(copied));
            time
        };
        (0..count).map(|_| copy()).collect()
    }

    /// The time of each of `count` hits; `None` when one is a miss or has other rows.
    #[must_use]
    pub fn hits(&self, clock: &SystemClock, count: usize) -> Option<Vec<Duration>> {
        self.cache.clear();
        self.store()?;
        let hit = || {
            let started = clock.now_monotonic();
            let found = self.find()?;
            let batches = found.batches.iter().map(|kept| kept.batch.clone());
            let rows: usize = batches.map(|batch| batch.num_rows()).sum();
            let time = clock.now_monotonic().duration_since(started);
            (rows == self.rows()).then_some(time)
        };
        (0..count).map(|_| hit()).collect()
    }

    /// The lookup of the key: the memory of a replica answers without waiting.
    fn find(&self) -> Option<Arc<CachedResult>> {
        let mut lookup = self.cache.find(&self.key);
        match lookup
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(found) => found,
            Poll::Pending => None,
        }
    }

    fn store(&self) -> Option<Arc<CachedResult>> {
        let version = DataVersion {
            table: "generated".to_owned(),
            token: "1".to_owned(),
        };
        let versions: DataVersions = std::iter::once(version).collect();
        let mut gathering = self.cache.gather(&self.key, Some(versions));
        for batch in &self.batches {
            gathering.add(batch, 0)?;
        }
        gathering.finish(ResultFacts {
            rows: u64::try_from(self.rows()).ok()?,
            bytes: 0,
            fingerprint: String::new(),
            computed_at: UtcTimestamp::from_unix_nanoseconds(0),
            plan_hash: String::new(),
        })
    }
}

/// The buffers of `batch`, whose columns are not nested, one after the other.
fn copied(batch: &RecordBatch) -> Vec<u8> {
    let columns: Vec<ArrayData> = batch
        .columns()
        .iter()
        .map(|column| column.to_data())
        .collect();
    let buffers = || columns.iter().flat_map(ArrayData::buffers);
    let mut copied = Vec::with_capacity(buffers().map(Buffer::len).sum());
    for buffer in buffers() {
        copied.extend_from_slice(buffer.as_slice());
    }
    copied
}

/// The batch `index`, whose rows follow those of the batch before it.
fn batch(index: u32) -> Option<RecordBatch> {
    let rows = index * BATCH_ROWS..(index + 1) * BATCH_ROWS;
    let numbers = Int64Array::from_iter_values(rows.clone().map(i64::from));
    let decimals = Float64Array::from_iter_values(rows.clone().map(f64::from));
    let texts = StringArray::from_iter_values(rows.map(|row| format!("generated text {row}")));
    let columns: [(&str, ArrayRef); 3] = [
        ("number", Arc::new(numbers)),
        ("decimal", Arc::new(decimals)),
        ("text", Arc::new(texts)),
    ];
    RecordBatch::try_from_iter(columns).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_miss_stores_what_a_hit_then_finds() {
        let (results, clock) = (StoredResults::of(2), SystemClock::new());
        assert_eq!(results.rows(), 2_000);
        assert_eq!(results.misses(&clock, 3).map(|times| times.len()), Some(3));
        assert_eq!(results.copies(&clock, 3).len(), 3);
        assert_eq!(results.hits(&clock, 3).map(|times| times.len()), Some(3));
    }
}
