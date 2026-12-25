//! The lookups of the shared tier (CCH-3.3, CCH-3.5, CCH-4.3).
//!
//! A read runs in a task of its own, once for each key at a time: the requests that ask for the
//! same key wait for that task, and a request that leaves does not stop it.

use std::collections::HashMap;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{
    CachedResult, DataVersions, GatheredBatch, MemoryHold, ObjectKey, OpenedObject, ResultKey,
    StoreError,
};
use arrow::buffer::MutableBuffer;
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::time::timeout;

use super::breaker::Ticket;
use super::{SharedTier, object};
use crate::budget::Reservation;
use crate::entries::Entry;
use crate::gathering::{around, length, surroundings};
use crate::metrics::{self, Discarded, Evicted, Tier};
use crate::rules::Verdict;

/// How long an opening that nobody waits for may take to end.
const LINGER: Duration = Duration::from_secs(20);

/// What a read ended with, once it ended.
type Outcome = Option<Option<Found>>;

/// An entry that was read, with what says whether it can still be used.
#[derive(Debug, Clone)]
struct Found {
    result: Arc<CachedResult>,
    versions: Arc<DataVersions>,
    mark: u64,
}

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
    ticket: Ticket,
}

/// The object of an entry in memory, and the memory it takes.
struct Fetched {
    bytes: MutableBuffer,
    memory: Reservation,
}

impl SharedTier {
    /// The entry of `key`, copied to the memory tier; `None` when there is none or it could not
    /// be had in time, or cannot be used (CCH-6.1, CCH-7.4).
    pub(crate) async fn find(self: &Arc<Self>, key: &ResultKey) -> Option<Arc<CachedResult>> {
        let found = match self.join(key) {
            Joined::Ended(found) => found,
            Joined::Reading(mut outcome) => {
                // The error is that of a read that ended without an outcome: a miss.
                let ended = outcome.wait_for(Option::is_some).await;
                let found = ended.ok().and_then(|outcome| outcome.clone().flatten());
                // A purge may have been applied since it was read, before this request came.
                found
                    .filter(|found| {
                        self.memory.verdict(&found.versions, found.mark) == Verdict::Usable
                    })
                    .map(|found| found.result)
            }
        };
        metrics::lookup(Tier::Shared, found.is_some());
        found
    }

    /// Joins the read of `key` in progress, or begins it.
    fn join(self: &Arc<Self>, key: &ResultKey) -> Joined {
        if !self.memory.is_told() {
            return Joined::Ended(None);
        }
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
        // It cannot be used, and the store still has it.
        if self.unremoved.size(&name).is_some() {
            return Joined::Ended(None);
        }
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
    /// or cannot be used any more is removed before the read ends, so that no other request finds
    /// it meanwhile.
    async fn read(&self, reading: Reading, outcome: &watch::Sender<Outcome>) {
        let Reading { key, name, ticket } = reading;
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
        match self.open(key, fetched).await {
            Opened::Entry(found) => {
                outcome.send_replace(Some(Some(found)));
            }
            Opened::Unused => {
                outcome.send_replace(Some(None));
            }
            Opened::Corrupt => {
                outcome.send_replace(Some(None));
                metrics::discarded(Tier::Shared, Discarded::Corrupt);
                self.take_away(name, size).await;
                self.monitor.entry_corrupt().await;
            }
            Opened::Covered(reason) => {
                outcome.send_replace(Some(None));
                if self.take_away(name, size).await {
                    metrics::evicted(Tier::Shared, reason, 1);
                }
            }
            Opened::Ahead => {
                outcome.send_replace(Some(None));
                self.read_marks_again().await;
            }
        }
    }

    /// The object at `name`, or `None` when there is none, it is too large to be an entry or
    /// memory has no room for it.
    async fn fetch(&self, name: &ObjectKey) -> Result<Option<Fetched>, StoreError> {
        let Some(mut opened) = self.begin(name).await? else {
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

    /// Begins to read the object at `name`, within the wait of CCH-3.5.
    ///
    /// Leaving an opening closes its connection. A store that takes longer than the wait only to
    /// connect would then never be found connected, and every read would begin again: the opening
    /// ends by itself in the background, one at a time, and leaves its connection for the next.
    async fn begin(&self, name: &ObjectKey) -> Result<Option<OpenedObject>, StoreError> {
        let (store, name) = (Arc::clone(&self.store), name.clone());
        let mut opening = Box::pin(async move { store.open(&name).await });
        if let Ok(opened) = timeout(self.settings.lookup_timeout, &mut opening).await {
            return opened;
        }
        if let Ok(alone) = Arc::clone(&self.lingering).try_acquire_owned() {
            tokio::spawn(async move {
                let _ended = timeout(LINGER, async move {
                    if let Ok(Some(mut opened)) = opening.await {
                        // A connection serves again once its response was read to the end.
                        while let Ok(Some(_)) = opened.content.next_part().await {}
                    }
                })
                .await;
                drop(alone);
            });
        }
        Err(StoreError::Unavailable)
    }

    /// Verifies the whole entry of `key` that was fetched and copies it to the memory tier.
    async fn open(&self, key: ResultKey, fetched: Fetched) -> Opened {
        let Fetched { bytes, memory } = fetched;
        let (cipher, place) = (Arc::clone(&self.key), key.clone());
        let opened = tokio::task::spawn_blocking(move || object::open(bytes, &place, &cipher));
        let Ok(opened) = opened.await else {
            return Opened::Unused;
        };
        let Some((metadata, batches)) = opened else {
            return Opened::Corrupt;
        };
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
            versions: metadata.versions.clone(),
            mark: metadata.mark,
            _surroundings: surroundings,
        };
        match self.memory.insert(key, entry) {
            Verdict::Usable => Opened::Entry(Found {
                result,
                versions: Arc::new(metadata.versions),
                mark: metadata.mark,
            }),
            Verdict::Purged => Opened::Covered(Evicted::Purge),
            Verdict::Withdrawn => Opened::Covered(Evicted::Withdrawn),
            Verdict::Ahead => Opened::Ahead,
            Verdict::Unknown => Opened::Unused,
        }
    }

    /// Removes the entry at `name`, of `size` bytes, which nobody may use, or remembers that it is
    /// still there, so that it is neither read nor told again (CCH-4.3, CCH-7.4); whether it was
    /// removed.
    async fn take_away(&self, name: ObjectKey, size: u64) -> bool {
        let removed = self.store.remove(&name, size).await.is_ok();
        if !removed {
            metrics::shared_failure();
            self.unremoved.remember(name, size);
        }
        removed
    }

    /// Reads the marks again, unless they are being read for another entry (CCH-7.4).
    async fn read_marks_again(&self) {
        if let (Some(marks), Ok(_alone)) = (&self.marks, self.rereading.try_acquire()) {
            marks.read_again().await;
        }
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
    Entry(Found),
    /// A valid entry that a purge or a withdrawal covers.
    Covered(Evicted),
    /// A valid entry of a mark that this replica does not know.
    Ahead,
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
