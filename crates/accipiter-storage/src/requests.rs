//! The statuses of the requests and their cancellation marks, kept in the work place so that any
//! replica answers for any request and cancels it (API-6.1, API-6.2, API-6.4):
//!
//! - `requests/<request_id>/status`: the current status of the request, with the digest of its
//!   owner, never the identity in clear (OPS-2.14 to OPS-2.14c). Only the replica that runs the
//!   request writes it.
//! - `requests/<request_id>/cancel`: its cancellation mark; the first mark is kept.
//!
//! A pass removes both once the status is past its time (OPS-2.5).

mod format;

use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    CancelledBy, ConditionalWrite, DatedEntry, DatedWorkStore, FoundStatus, ObjectKey, ObjectStore,
    Ownership, PortFuture, RequestOwner, RequestStatus, RequestStatuses, StoreError, UtcTimestamp,
};

use crate::owner_digest::OwnerDigestKey;

/// The prefix of the keys of every request.
const PREFIX: &str = "requests";

/// How much longer than a status that ended one that its replica left in progress is kept: no
/// request lasts so long without writing its status.
const LEFT_IN_PROGRESS: Duration = Duration::from_hours(24);

/// The statuses kept in a work place.
#[derive(Debug)]
pub struct WorkRequestStatuses<S> {
    store: S,
    owner_key: OwnerDigestKey,
}

impl<S: ObjectStore> WorkRequestStatuses<S> {
    /// The statuses kept in `store`, the work place (OPS-2), whose owners are written and read
    /// with the owner digest key `owner_key` (OPS-2.14b, OPS-2.14c).
    pub const fn new(store: S, owner_key: OwnerDigestKey) -> Self {
        Self { store, owner_key }
    }

    async fn write_status(
        &self,
        owner: &RequestOwner,
        status: &RequestStatus,
    ) -> Result<(), StoreError> {
        let key = key(status.request_id, "status")?;
        let digest = self.owner_key.digest(&owner.issuer_id, &owner.subject);
        let bytes = format::status_bytes(&digest, status)?;
        let written = match self.store.read(&key).await? {
            Some(object) => self.store.update(&key, bytes, &object.version).await?,
            None => self.store.create(&key, bytes).await?,
        };
        match written {
            ConditionalWrite::Written(_) => Ok(()),
            ConditionalWrite::Rejected => Err(StoreError::Unavailable),
        }
    }

    async fn read_status(
        &self,
        request_id: RequestId,
        reader: &RequestOwner,
    ) -> Result<Option<FoundStatus>, StoreError> {
        let Some(object) = self.store.read(&key(request_id, "status")?).await? else {
            return Ok(None);
        };
        let (digest, status) = format::parse_status(&object.bytes, request_id)?;
        let ownership = if self
            .owner_key
            .matches(&digest, &reader.issuer_id, &reader.subject)
        {
            Ownership::Owner
        } else {
            Ownership::Other
        };
        Ok(Some(FoundStatus { status, ownership }))
    }

    async fn write_mark(&self, request_id: RequestId, by: CancelledBy) -> Result<(), StoreError> {
        let key = key(request_id, "cancel")?;
        let bytes = format::mark_bytes(by);
        match self.store.create(&key, bytes).await? {
            ConditionalWrite::Written(_) | ConditionalWrite::Rejected => Ok(()),
        }
    }

    async fn read_mark(&self, request_id: RequestId) -> Result<Option<CancelledBy>, StoreError> {
        match self.store.read(&key(request_id, "cancel")?).await? {
            None => Ok(None),
            Some(object) => format::parse_mark(&object.bytes).map(Some),
        }
    }
}

impl<S: DatedWorkStore> WorkRequestStatuses<S> {
    /// Removes the status and the mark of each request that ended `retention` or more before
    /// `now`, and what a replica that stopped left behind (API-6.4, OPS-2.5).
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the place does not answer; what it removed stays removed.
    pub async fn remove_expired(
        &self,
        now: UtcTimestamp,
        retention: Duration,
    ) -> Result<(), StoreError> {
        let prefix = ObjectKey::new(PREFIX).ok_or(StoreError::Unavailable)?;
        for entry in self.store.list_dated(&prefix).await? {
            if older(entry.written_at, now, retention)
                && self.is_past(&entry, now, retention).await?
            {
                self.store.delete(&entry.key).await?;
            }
        }
        Ok(())
    }

    /// Whether `entry`, written `retention` ago or more, is past its time.
    async fn is_past(
        &self,
        entry: &DatedEntry,
        now: UtcTimestamp,
        retention: Duration,
    ) -> Result<bool, StoreError> {
        if older(entry.written_at, now, retention + LEFT_IN_PROGRESS) {
            return Ok(true);
        }
        let mut segments = entry.key.as_str().split('/').skip(1);
        let request = segments.next().and_then(|id| RequestId::parse(id).ok());
        let Some(request_id) = request else {
            return Ok(true);
        };
        let Some(status) = self.store.read(&key(request_id, "status")?).await? else {
            return Ok(true);
        };
        // A status of another form tells nothing, as if it were not there.
        let Ok((_, status)) = format::parse_status(&status.bytes, request_id) else {
            return Ok(true);
        };
        let ended = status.state.ended_at();
        Ok(ended.is_some_and(|ended| older(ended, now, retention)))
    }
}

/// Whether `at` lies `time` or more before `now`.
pub(crate) fn older(at: UtcTimestamp, now: UtcTimestamp, time: Duration) -> bool {
    let time = i128::try_from(time.as_nanos()).unwrap_or(i128::MAX);
    now.unix_nanoseconds().saturating_sub(at.unix_nanoseconds()) >= time
}

impl<S: ObjectStore> RequestStatuses for WorkRequestStatuses<S> {
    fn write<'a>(
        &'a self,
        owner: &'a RequestOwner,
        status: &'a RequestStatus,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(self.write_status(owner, status))
    }

    fn read<'a>(
        &'a self,
        request_id: RequestId,
        reader: &'a RequestOwner,
    ) -> PortFuture<'a, Result<Option<FoundStatus>, StoreError>> {
        Box::pin(self.read_status(request_id, reader))
    }

    fn mark_cancelled(
        &self,
        request_id: RequestId,
        by: CancelledBy,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(self.write_mark(request_id, by))
    }

    fn cancellation_mark(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<CancelledBy>, StoreError>> {
        Box::pin(self.read_mark(request_id))
    }
}

/// The key of the object `name` of the request `request_id`.
fn key(request_id: RequestId, name: &str) -> Result<ObjectKey, StoreError> {
    ObjectKey::new(&format!("{PREFIX}/{request_id}/{name}")).ok_or(StoreError::Unavailable)
}

#[cfg(test)]
mod tests;
