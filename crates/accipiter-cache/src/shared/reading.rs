//! The lookups of the shared tier (CCH-3.3, CCH-3.5, CCH-4.3).
//!
//! A read runs in a task of its own, once for each key at a time: the requests that ask for the
//! same key wait for that task, and a request that leaves does not stop it.

use std::collections::HashMap;
use std::sync::{Arc, MutexGuard, PoisonError};

use accipiter_ports::{
    CacheMark, CachedResult, GatheredBatch, MemoryHold, ObjectKey, ResultKey, StoreError,
};
use arrow::buffer::MutableBuffer;
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::time::timeout;

use super::breaker::Ticket;
use super::{SharedTier, object};
use crate::budget::Reservation;
use crate::gathering::{around, length, surroundings};
use crate::memory::Entry;
use crate::metrics::{self, Discarded, Tier};

/// What a read ended with, once it ended.
type Outcome = Option<Option<Arc<CachedResult>>>;

/// A read in progress.
pub(super) struct Flight {
    outcome: watch::Receiver<Outcome>,
    /// Whether it tries the tier after a pause: nobody else waits for it (CCH-3.5a).
    trial: bool,
}

/// One read to make.
struct Reading {
    key: ResultKey,
    name: ObjectKey,
    /// The last mark this replica knows (CCH-7.4).
    known: CacheMark,
    ticket: Ticket,
}

/// The object of an entry in memory, and the memory it takes.
struct Fetched {
    bytes: MutableBuffer,
    memory: Reservation,
}

impl SharedTier {
    /// The entry of `key`, copied to the memory tier; `None` when there is none or it could not
    /// be had in time. `known` is the last mark this replica knows.
    pub(crate) async fn find(
        self: &Arc<Self>,
        key: &ResultKey,
        known: CacheMark,
    ) -> Option<Arc<CachedResult>> {
        let found = match self.join(key, known) {
            Joined::Ended(found) => found,
            Joined::Reading(mut outcome) => {
                // The error is that of a read that ended without an outcome: a miss.
                let ended = outcome.wait_for(Option::is_some).await;
                ended.ok().and_then(|outcome| outcome.clone().flatten())
            }
        };
        metrics::lookup(Tier::Shared, found.is_some());
        found
    }

    /// Joins the read of `key` in progress, or begins it.
    fn join(self: &Arc<Self>, key: &ResultKey, known: CacheMark) -> Joined {
        let mut flights = self.flights();
        if let Some(flight) = flights.get(key) {
            return if flight.trial {
                Joined::Ended(None)
            } else {
                Joined::Reading(flight.outcome.clone())
            };
        }
        // The read of another may have ended since this one looked in memory: it left its entry
        // there before it left the list.
        if let Some(found) = self.memory.find(key) {
            return Joined::Ended(Some(found));
        }
        let (Some(name), Ok(runtime)) = (self.names.entry(key), Handle::try_current()) else {
            return Joined::Ended(None);
        };
        let Some(ticket) = self.breaker.admit_read() else {
            return Joined::Ended(None);
        };
        let (sender, outcome) = watch::channel(None);
        let flight = Flight {
            outcome: outcome.clone(),
            trial: ticket.is_trial(),
        };
        flights.insert(key.clone(), flight);
        drop(flights);
        let landing = Landing {
            tier: Arc::clone(self),
            key: key.clone(),
        };
        let reading = Reading {
            key: key.clone(),
            name,
            known,
            ticket,
        };
        runtime.spawn(async move {
            let tier = Arc::clone(&landing.tier);
            tier.read(reading, &sender).await;
            drop(landing);
        });
        Joined::Reading(outcome)
    }

    /// Reads the entry and tells `outcome` as soon as it is known. An entry that does not verify
    /// is removed before the read ends, so that no other request finds it meanwhile.
    async fn read(&self, reading: Reading, outcome: &watch::Sender<Outcome>) {
        let Reading {
            key,
            name,
            known,
            ticket,
        } = reading;
        let fetched = timeout(self.settings.read_timeout, self.fetch(&name)).await;
        let Ok(Ok(fetched)) = fetched else {
            metrics::shared_failure();
            ticket.failed();
            outcome.send_replace(Some(None));
            return;
        };
        ticket.answered();
        let Some(fetched) = fetched else {
            outcome.send_replace(Some(None));
            return;
        };
        let size = length(fetched.bytes.len());
        match self.open(key, fetched, known).await {
            Opened::Entry(found) => {
                outcome.send_replace(Some(Some(found)));
            }
            Opened::Unused => {
                outcome.send_replace(Some(None));
            }
            Opened::Corrupt => {
                outcome.send_replace(Some(None));
                metrics::discarded(Tier::Shared, Discarded::Corrupt);
                self.remove_corrupt(&name, size).await;
            }
        }
    }

    /// The object at `name`, or `None` when there is none, it is too large to be an entry or
    /// memory has no room for it.
    async fn fetch(&self, name: &ObjectKey) -> Result<Option<Fetched>, StoreError> {
        let opened = timeout(self.settings.lookup_timeout, self.store.open(name)).await;
        let Some(mut opened) = opened.map_err(|_| StoreError::Unavailable)?? else {
            return Ok(None);
        };
        if opened.size > object::max_object(self.max_entry) {
            return Ok(None);
        }
        let (Some(memory), Ok(size)) = (
            self.memory.reserve(opened.size),
            usize::try_from(opened.size),
        ) else {
            return Ok(None);
        };
        let mut bytes = MutableBuffer::with_capacity(size);
        while let Some(part) = opened.content.next_part().await? {
            if bytes.len() + part.len() > size {
                return Err(StoreError::Unavailable);
            }
            bytes.extend_from_slice(&part);
        }
        if bytes.len() < size {
            return Err(StoreError::Unavailable);
        }
        Ok(Some(Fetched { bytes, memory }))
    }

    /// Verifies the whole entry of `key` that was fetched and copies it to the memory tier.
    async fn open(&self, key: ResultKey, fetched: Fetched, known: CacheMark) -> Opened {
        let Fetched { bytes, memory } = fetched;
        let (cipher, place) = (Arc::clone(&self.key), key.clone());
        let opened = tokio::task::spawn_blocking(move || object::open(bytes, &place, &cipher));
        let Ok(opened) = opened.await else {
            return Opened::Unused;
        };
        let Some((metadata, batches)) = opened else {
            return Opened::Corrupt;
        };
        if metadata.mark > known {
            return Opened::Unused;
        }
        let surroundings = surroundings(&key, &metadata.versions);
        let arrays = batches.iter().map(around).fold(0, u64::saturating_add);
        let Some(surroundings) = self.memory.reserve(surroundings.saturating_add(arrays)) else {
            return Opened::Unused;
        };
        // Every batch is over the same bytes: they are given back with the last one.
        let memory = Arc::new(memory);
        let batches = batches.into_iter().zip(metadata.batch_bytes);
        let batches = batches.map(|(batch, bytes)| GatheredBatch {
            batch,
            bytes,
            hold: MemoryHold::new(Arc::clone(&memory)),
        });
        let result = Arc::new(CachedResult {
            facts: metadata.facts,
            batches: batches.collect(),
        });
        let entry = Entry {
            result: Arc::clone(&result),
            versions: metadata.versions,
            _surroundings: surroundings,
        };
        self.memory.insert(key, entry);
        Opened::Entry(result)
    }

    /// Removes the entry at `name`, of `size` bytes, that did not verify (CCH-4.3).
    async fn remove_corrupt(&self, name: &ObjectKey, size: u64) {
        if self.store.remove(name, size).await.is_err() {
            metrics::shared_failure();
        }
        self.monitor.entry_corrupt().await;
    }

    fn flights(&self) -> MutexGuard<'_, HashMap<ResultKey, Flight>> {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What a request finds when it joins the reads.
enum Joined {
    /// Nothing to wait for.
    Ended(Option<Arc<CachedResult>>),
    /// A read whose outcome it waits for.
    Reading(watch::Receiver<Outcome>),
}

/// What a fetched object is.
enum Opened {
    Entry(Arc<CachedResult>),
    /// A valid entry that this replica cannot use now.
    Unused,
    /// Not what was written under its name.
    Corrupt,
}

/// Takes the read out of the list when it ends, however it ends.
struct Landing {
    tier: Arc<SharedTier>,
    key: ResultKey,
}

impl Drop for Landing {
    fn drop(&mut self) {
        self.tier.flights().remove(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::time::Duration;

    use accipiter_ports::{
        ByteSize, CacheMonitor, CachePartition, DatedEntry, ObjectContent, OpenedObject,
        PortFuture, ResultFacts, SeededRandomness, SharedStore, TestClock, UtcTimestamp,
    };
    use arrow::array::{Int64Array, RecordBatch};
    use arrow::datatypes::{DataType, Field, Schema};

    use super::super::{CacheKey, Finished, SharedParts, SharedSettings};
    use super::*;
    use crate::memory::Memory;

    /// The objects of the store, and how many entries were told corrupt.
    #[derive(Default)]
    struct Kept {
        objects: Mutex<BTreeMap<String, Vec<u8>>>,
        corrupt: Mutex<u32>,
    }

    struct Whole(Option<Vec<u8>>);

    impl ObjectContent for Whole {
        fn next_part(&mut self) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
            Box::pin(std::future::ready(Ok(self.0.take())))
        }
    }

    impl SharedStore for Kept {
        fn open<'a>(
            &'a self,
            key: &'a ObjectKey,
        ) -> PortFuture<'a, Result<Option<OpenedObject>, StoreError>> {
            let bytes = self.objects.lock().unwrap().get(key.as_str()).cloned();
            let opened = bytes.map(|bytes| OpenedObject {
                size: length(bytes.len()),
                content: Box::new(Whole(Some(bytes))),
            });
            Box::pin(std::future::ready(Ok(opened)))
        }

        fn create<'a>(
            &'a self,
            key: &'a ObjectKey,
            bytes: Vec<u8>,
        ) -> PortFuture<'a, Result<bool, StoreError>> {
            let mut objects = self.objects.lock().unwrap();
            objects.insert(key.as_str().to_owned(), bytes);
            Box::pin(std::future::ready(Ok(true)))
        }

        fn remove<'a>(
            &'a self,
            key: &'a ObjectKey,
            _size: u64,
        ) -> PortFuture<'a, Result<(), StoreError>> {
            self.objects.lock().unwrap().remove(key.as_str());
            Box::pin(std::future::ready(Ok(())))
        }

        fn recount<'a>(
            &'a self,
            _folders: &'a [ObjectKey],
        ) -> PortFuture<'a, Result<Vec<DatedEntry>, StoreError>> {
            Box::pin(std::future::ready(Ok(Vec::new())))
        }

        fn is_near_full(&self) -> bool {
            false
        }
    }

    impl CacheMonitor for Kept {
        fn entry_corrupt(&self) -> PortFuture<'_, ()> {
            *self.corrupt.lock().unwrap() += 1;
            Box::pin(std::future::ready(()))
        }
    }

    /// A replica over `kept`, with nothing in memory.
    fn tier(kept: &Arc<Kept>) -> Arc<SharedTier> {
        let size = ByteSize::new(1 << 20);
        let settings = SharedSettings {
            max_bytes: size,
            max_entries: 1_000,
            lookup_timeout: Duration::from_secs(5),
            read_timeout: Duration::from_secs(5),
        };
        let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
        let memory = Arc::new(Memory::new(size, Arc::clone(&clock) as _));
        let parts = SharedParts {
            store: Arc::clone(kept) as _,
            key: CacheKey::new(&[7; 32]).unwrap(),
            clock,
            randomness: Arc::new(SeededRandomness::new(1)),
            monitor: Arc::clone(kept) as _,
            engine_versions: Vec::new(),
        };
        Arc::new(SharedTier::new(memory, size, settings, parts))
    }

    /// A result whose execution began at `mark`, and the size of its stream.
    fn finished(key: &ResultKey, mark: CacheMark) -> Finished {
        let schema = Schema::new(vec![Field::new("number", DataType::Int64, false)]);
        let numbers = Arc::new(Int64Array::from(vec![1, 2, 3]));
        let batch = RecordBatch::try_new(Arc::new(schema), vec![numbers]).unwrap();
        let mut stream = arrow::ipc::writer::StreamWriter::try_new(Vec::new(), &batch.schema());
        stream.as_mut().unwrap().write(&batch).unwrap();
        let stream = stream.unwrap().into_inner().unwrap().len();
        let facts = ResultFacts {
            rows: 3,
            bytes: 24,
            fingerprint: "f".to_owned(),
            computed_at: UtcTimestamp::from_unix_nanoseconds(1),
            plan_hash: "p".to_owned(),
        };
        let batches = vec![GatheredBatch {
            batch,
            bytes: 24,
            hold: MemoryHold::new(()),
        }];
        Finished {
            key: key.clone(),
            result: Arc::new(CachedResult { facts, batches }),
            versions: std::iter::empty().collect(),
            mark,
            stream: length(stream),
        }
    }

    #[test]
    fn cch_4_2a_an_entry_of_a_mark_this_replica_does_not_know_is_a_miss_and_stays() {
        let kept = Arc::new(Kept::default());
        let key = ResultKey {
            partition: CachePartition {
                dialect: "test".to_owned(),
                engine_version: "1".to_owned(),
            },
            key: "abc".to_owned(),
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            tier(&kept).store(finished(&key, CacheMark(3)));
            for _ in 0..500 {
                if !kept.objects.lock().unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(tier(&kept).find(&key, CacheMark(2)).await.is_none());
            assert_eq!(kept.objects.lock().unwrap().len(), 1);
            assert_eq!(*kept.corrupt.lock().unwrap(), 0);
            let found = tier(&kept).find(&key, CacheMark(3)).await.unwrap();
            assert_eq!(found.facts.rows, 3);
        });
    }
}
