//! The writes to the shared tier (CCH-3.4, CCH-3.4a): in tasks of their own, so that no response
//! waits for them.

use std::sync::Arc;

use accipiter_ports::{CachedResult, DataVersions, ObjectKey, ResultKey, StoreError, StoreRoom};
use tokio::runtime::Handle;
use tokio::sync::OwnedSemaphorePermit;

use super::SharedTier;
use super::breaker::Ticket;
use super::metadata::Metadata;
use super::object::Clear;
use crate::budget::Reservation;
use crate::gathering::length;
use crate::metrics::{self, Discarded, Tier};

/// A result to be stored in the shared tier.
pub(crate) struct Finished {
    pub(crate) key: ResultKey,
    pub(crate) result: Arc<CachedResult>,
    pub(crate) versions: DataVersions,
    /// The number of the last mark known when its execution began (CCH-7.4).
    pub(crate) mark: u64,
    /// The size of its Arrow IPC stream.
    pub(crate) stream: u64,
}

/// A write that was admitted, with what it holds until it ends.
struct Pending {
    name: ObjectKey,
    clear: Clear,
    result: Arc<CachedResult>,
    ticket: Ticket,
    /// Its room in the work place.
    room: Box<dyn StoreRoom>,
    /// The memory of the object.
    memory: Reservation,
    permit: OwnedSemaphorePermit,
}

impl SharedTier {
    /// Writes `finished` in a task, if it can be written now; it never waits.
    pub(crate) fn store(self: &Arc<Self>, finished: Finished) {
        let Ok(runtime) = Handle::try_current() else {
            return;
        };
        match self.admit(finished) {
            Ok(Some(pending)) => {
                let tier = Arc::clone(self);
                runtime.spawn(async move { tier.write(pending).await });
            }
            Ok(None) => {}
            Err(reason) => metrics::discarded(Tier::Shared, reason),
        }
    }

    /// Admits the write of `finished`; `None` when it has no place in the tier or the tier is not
    /// asked now.
    fn admit(&self, finished: Finished) -> Result<Option<Pending>, Discarded> {
        let Some(name) = self.names.entry(&finished.key) else {
            return Ok(None);
        };
        let Some(ticket) = self.breaker.admit_write() else {
            return Ok(None);
        };
        let permit = Arc::clone(&self.writes).try_acquire_owned();
        let permit = permit.map_err(|_| Discarded::Pending)?;
        let metadata = Metadata::of(&finished.result, finished.versions, finished.mark);
        let clear = Clear::new(finished.key, &metadata, finished.stream);
        let clear = clear.ok_or(Discarded::TooLarge)?;
        let size = length(clear.size());
        // The work place keeps its room for the closed sessions (CCH-5.4b).
        let room = self.store.admit(size).ok_or(Discarded::NoRoom)?;
        let memory = self.memory.reserve(size);
        Ok(Some(Pending {
            name,
            clear,
            result: finished.result,
            ticket,
            room,
            memory: memory.ok_or(Discarded::NoRoom)?,
            permit,
        }))
    }

    /// Encrypts and writes one entry, unless there is one with its name. A failure is counted and
    /// not tried again.
    async fn write(&self, pending: Pending) {
        let Pending {
            name,
            clear,
            result,
            ticket,
            room,
            memory,
            permit,
        } = pending;
        let mut nonce = [0; _];
        if self.randomness.fill(&mut nonce).is_err() {
            metrics::shared_failure();
            return;
        }
        let key = Arc::clone(&self.key);
        let sealed = tokio::task::spawn_blocking(move || clear.seal(&result, &key, nonce)).await;
        let Ok(Some(object)) = sealed else {
            tracing::warn!("an entry of the shared cache could not be encrypted");
            metrics::shared_failure();
            return;
        };
        self.remove_unremoved(&name).await;
        match self.store.create_in(room, &name, object).await {
            Ok(_) => ticket.answered(),
            Err(StoreError::Full) => metrics::discarded(Tier::Shared, Discarded::NoRoom),
            Err(StoreError::Unavailable) => {
                metrics::shared_failure();
                ticket.failed();
            }
        }
        drop((memory, permit));
    }

    /// Tries once more to remove the entry at `name` if nobody may use it and it is still there,
    /// so that another takes its place (CCH-4.3).
    async fn remove_unremoved(&self, name: &ObjectKey) {
        let Some(size) = self.unremoved.size(name) else {
            return;
        };
        match self.store.remove(name, size).await {
            Ok(()) => self.unremoved.forget(name),
            Err(_) => metrics::shared_failure(),
        }
    }
}
