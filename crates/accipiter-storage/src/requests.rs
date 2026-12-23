//! The statuses of the requests and their cancellation marks, kept in the durable place so that
//! any replica answers for any request and cancels it (API-6.1, API-6.2, OPS-2).
//!
//! The durable place is only appended to (OPS-2.2), so each write is a new object, created
//! "only if absent" (OPS-2.3):
//!
//! - `requests/<request_id>/status/<n>`: the `n`-th status of the request, `n` in 20 decimal
//!   digits from 0, so that the last in key order is the current one. Each holds the digest of
//!   the owner, never the identity in clear, written in the keyed form and read in both forms
//!   (OPS-2.14 to OPS-2.14c). Only the replica that runs the request writes them.
//! - `requests/<request_id>/cancel`: its cancellation mark; the first mark is kept.
//!
//! Nothing here deletes: in 0.3.0 the statuses are not deleted, and the core stops answering for
//! one once its retention passed (API-6.4).

mod format;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    CancelledBy, ConditionalWrite, FoundStatus, ObjectEntry, ObjectForm, ObjectKey, ObjectStore,
    Ownership, PortFuture, RequestOwner, RequestStatus, RequestStatuses, StoreError,
};

use crate::owner_digest::{OwnerDigestKey, is_owner_digest};

/// The prefix of the keys of every request.
const PREFIX: &str = "requests";

/// The statuses kept in a durable place.
#[derive(Debug)]
pub struct DurableRequestStatuses<S> {
    store: S,
    owner_key: OwnerDigestKey,
}

impl<S: ObjectStore> DurableRequestStatuses<S> {
    /// The statuses kept in `store`, the durable place (OPS-2), whose owners are written and
    /// read with the owner digest key `owner_key` (OPS-2.14b, OPS-2.14c).
    pub const fn new(store: S, owner_key: OwnerDigestKey) -> Self {
        Self { store, owner_key }
    }

    async fn write_status(
        &self,
        owner: &RequestOwner,
        status: &RequestStatus,
    ) -> Result<(), StoreError> {
        let written = self.statuses(status.request_id).await?;
        let next = u64::try_from(written.len()).map_err(|_| StoreError::Unavailable)?;
        let key = key(status.request_id, &format!("status/{next:020}"))?;
        let digest = self.owner_key.keyed(&owner.issuer_id, &owner.subject);
        let bytes = format::status_bytes(&digest, status)?;
        match self.store.create(&key, bytes).await? {
            ConditionalWrite::Written(_) => Ok(()),
            ConditionalWrite::Rejected => Err(StoreError::Unavailable),
        }
    }

    async fn read_status(
        &self,
        request_id: RequestId,
        reader: &RequestOwner,
    ) -> Result<Option<FoundStatus>, StoreError> {
        let Some(last) = self.statuses(request_id).await?.pop() else {
            return Ok(None);
        };
        let Some(object) = self.store.read(&last.key).await? else {
            return Err(StoreError::Unavailable);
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

    /// The status objects of `request_id`, in the order they were written.
    async fn statuses(&self, request_id: RequestId) -> Result<Vec<ObjectEntry>, StoreError> {
        self.store.list(Some(&key(request_id, "status")?)).await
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

impl<S: ObjectStore> RequestStatuses for DurableRequestStatuses<S> {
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

/// The form of the object of the durable place at `key` with the content `bytes`: whether it is a
/// status or a cancellation mark of a request (ADM-10.9).
#[must_use]
pub fn request_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    let Some((PREFIX, name)) = key.as_str().split_once('/') else {
        return ObjectForm::Undefined;
    };
    let named = name
        .split_once('/')
        .and_then(|(request_id, object)| Some((RequestId::parse(request_id).ok()?, object)));
    let valid = match named {
        Some((_, "cancel")) => format::parse_mark(bytes).is_ok(),
        Some((request_id, object)) => {
            is_status_name(object)
                && format::parse_status(bytes, request_id)
                    .is_ok_and(|(owner, _)| is_owner_digest(&owner))
        }
        None => false,
    };
    ObjectForm::of(valid)
}

/// Whether `object` is `status/<n>`, with `n` in 20 decimal digits.
fn is_status_name(object: &str) -> bool {
    object.strip_prefix("status/").is_some_and(|number| {
        number.len() == 20 && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// The key of the object `name` of the request `request_id`.
fn key(request_id: RequestId, name: &str) -> Result<ObjectKey, StoreError> {
    ObjectKey::new(&format!("{PREFIX}/{request_id}/{name}")).ok_or(StoreError::Unavailable)
}

#[cfg(test)]
mod tests;
