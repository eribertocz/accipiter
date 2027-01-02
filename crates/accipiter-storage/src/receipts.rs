//! The receipts kept in the durable place under their `request_id`, readable by the identity
//! that made the request only (API-4.2, ERR-1.7, OPS-2).
//!
//! Each receipt is one object, `receipts/<request_id>`, written "only if absent" (OPS-2.3), and
//! "only if unchanged" by a job that runs again (JOB-2.3). Its content is two lines: the owner
//! digest (OPS-2.14 to OPS-2.14c) and the compact JWS of the receipt. The owner is kept only as
//! that digest, so the durable place never holds the identity in clear. An auditor reads a receipt
//! whoever made it (RCP-6.4a, RCP-6.7a). Nothing here deletes: the expiry of the audit log
//! deletes a kept receipt with the start record of its request (RCP-5.1a), and a receipt deleted
//! so reads as one that never existed (RCP-6.1).

use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::{
    ConditionalWrite, KeptReceipts, ObjectForm, ObjectKey, ObjectStore, PortFuture, ReceiptOwner,
    StoreError,
};

use crate::owner_digest::{OwnerDigestKey, is_owner_digest};

/// The prefix of the key of every kept receipt.
const PREFIX: &str = "receipts";

/// How often the receipt of a job that ran again is written, when another run gets ahead.
const ATTEMPTS: usize = 3;

/// The receipts kept in a durable place.
#[derive(Debug)]
pub struct DurableReceipts<S> {
    store: S,
    owner_key: OwnerDigestKey,
}

impl<S: ObjectStore> DurableReceipts<S> {
    /// The receipts kept in `store`, the durable place (OPS-2), whose owners are written and
    /// read with the owner digest key `owner_key` (OPS-2.14b, OPS-2.14c).
    pub const fn new(store: S, owner_key: OwnerDigestKey) -> Self {
        Self { store, owner_key }
    }

    async fn write(
        &self,
        request_id: RequestId,
        owner: &ReceiptOwner,
        receipt: &SignedReceipt,
    ) -> Result<(), StoreError> {
        let content = self.content(owner, receipt);
        match self.store.create(&key(request_id)?, content).await? {
            ConditionalWrite::Written(_) => Ok(()),
            ConditionalWrite::Rejected => Err(StoreError::Unavailable),
        }
    }

    async fn write_again(
        &self,
        request_id: RequestId,
        owner: &ReceiptOwner,
        receipt: &SignedReceipt,
    ) -> Result<(), StoreError> {
        let key = key(request_id)?;
        let (issuer_id, subject) = (&owner.issuer_id, &owner.subject);
        for _ in 0..ATTEMPTS {
            let content = self.content(owner, receipt);
            let write = match self.store.read(&key).await? {
                None => self.store.create(&key, content).await?,
                Some(object) => {
                    let (of, _) = lines(&object.bytes).ok_or(StoreError::Unavailable)?;
                    if !self.owner_key.matches(of, issuer_id, subject) {
                        return Err(StoreError::Unavailable);
                    }
                    self.store.update(&key, content, &object.version).await?
                }
            };
            if let ConditionalWrite::Written(_) = write {
                return Ok(());
            }
        }
        Err(StoreError::Unavailable)
    }

    /// The object of `receipt`, of `owner`.
    fn content(&self, owner: &ReceiptOwner, receipt: &SignedReceipt) -> Vec<u8> {
        let owner = self.owner_key.digest(&owner.issuer_id, &owner.subject);
        format!("{owner}\n{}\n", receipt.as_str()).into_bytes()
    }

    async fn read(
        &self,
        request_id: RequestId,
        owner: &ReceiptOwner,
    ) -> Result<Option<SignedReceipt>, StoreError> {
        match self.stored(request_id).await? {
            Some((stored_owner, receipt))
                if self
                    .owner_key
                    .matches(&stored_owner, &owner.issuer_id, &owner.subject) =>
            {
                signed(&receipt)
            }
            _ => Ok(None),
        }
    }

    /// The digest of the owner and the compact JWS kept for `request_id`, if any.
    async fn stored(&self, request_id: RequestId) -> Result<Option<(String, String)>, StoreError> {
        let Some(object) = self.store.read(&key(request_id)?).await? else {
            return Ok(None);
        };
        let (owner, receipt) = lines(&object.bytes).ok_or(StoreError::Unavailable)?;
        Ok(Some((owner.to_owned(), receipt.to_owned())))
    }
}

impl<S: ObjectStore> KeptReceipts for DurableReceipts<S> {
    fn keep<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(self.write(request_id, owner, receipt))
    }

    fn keep_again<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(self.write_again(request_id, owner, receipt))
    }

    fn find<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
    ) -> PortFuture<'a, Result<Option<SignedReceipt>, StoreError>> {
        Box::pin(self.read(request_id, owner))
    }

    fn find_any(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<SignedReceipt>, StoreError>> {
        Box::pin(async move {
            match self.stored(request_id).await? {
                Some((_, receipt)) => signed(&receipt),
                None => Ok(None),
            }
        })
    }
}

/// The kept compact JWS `receipt`.
fn signed(receipt: &str) -> Result<Option<SignedReceipt>, StoreError> {
    SignedReceipt::try_from(receipt.to_owned())
        .map(Some)
        .map_err(|_| StoreError::Unavailable)
}

/// The two lines of the content `bytes`: the digest of the owner and the receipt.
fn lines(bytes: &[u8]) -> Option<(&str, &str)> {
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    Some((lines.next()?, lines.next()?))
}

/// The form of the object of the durable place at `key` with the content `bytes`: whether it is
/// a kept receipt (ADM-10.9).
#[must_use]
pub fn kept_receipt_form(key: &ObjectKey, bytes: &[u8]) -> ObjectForm {
    let Some((PREFIX, name)) = key.as_str().split_once('/') else {
        return ObjectForm::Undefined;
    };
    let is_receipt = lines(bytes).is_some_and(|(owner, receipt)| {
        is_owner_digest(owner) && SignedReceipt::try_from(receipt.to_owned()).is_ok()
    });
    ObjectForm::of(is_receipt && RequestId::parse(name).is_ok())
}

/// The key of the receipt of `request_id`.
fn key(request_id: RequestId) -> Result<ObjectKey, StoreError> {
    ObjectKey::new(&format!("{PREFIX}/{request_id}")).ok_or(StoreError::Unavailable)
}

#[cfg(test)]
mod tests;
