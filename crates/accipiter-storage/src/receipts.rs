//! The receipts kept in the durable place under their `request_id`, readable by the identity
//! that made the request only (API-4.2, ERR-1.7, OPS-2).
//!
//! Each receipt is one object, `receipts/<request_id>`, written "only if absent" (OPS-2.3). Its
//! content is two lines: the owner digest, written in the unkeyed form and read in both forms
//! (OPS-2.14 to OPS-2.14c), and the compact JWS of the receipt. The owner is kept only as that
//! digest, so the durable place never holds the identity in clear. An auditor reads a receipt
//! whoever made it (RCP-6.4a, RCP-6.7a). Nothing here deletes: in 0.3.0 kept receipts are not
//! deleted.

use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::{
    ConditionalWrite, KeptReceipts, ObjectKey, ObjectStore, PortFuture, ReceiptOwner, StoreError,
};

use crate::owner_digest::{OwnerDigestKey, unkeyed};

/// The prefix of the key of every kept receipt.
const PREFIX: &str = "receipts";

/// The receipts kept in a durable place.
#[derive(Debug)]
pub struct DurableReceipts<S> {
    store: S,
    owner_key: OwnerDigestKey,
}

impl<S: ObjectStore> DurableReceipts<S> {
    /// The receipts kept in `store`, the durable place (OPS-2), whose owners are read with the
    /// owner digest key `owner_key` (OPS-2.14b).
    pub const fn new(store: S, owner_key: OwnerDigestKey) -> Self {
        Self { store, owner_key }
    }

    async fn write(
        &self,
        request_id: RequestId,
        owner: &ReceiptOwner,
        receipt: &SignedReceipt,
    ) -> Result<(), StoreError> {
        let key = key(request_id)?;
        let content = format!(
            "{}\n{}\n",
            unkeyed(&owner.issuer_id, &owner.subject),
            receipt.as_str()
        );
        match self.store.create(&key, content.into_bytes()).await? {
            ConditionalWrite::Written(_) => Ok(()),
            ConditionalWrite::Rejected => Err(StoreError::Unavailable),
        }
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
        let text = String::from_utf8(object.bytes).map_err(|_| StoreError::Unavailable)?;
        let mut lines = text.lines();
        let (Some(stored_owner), Some(receipt)) = (lines.next(), lines.next()) else {
            return Err(StoreError::Unavailable);
        };
        Ok(Some((stored_owner.to_owned(), receipt.to_owned())))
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

/// The key of the receipt of `request_id`.
fn key(request_id: RequestId) -> Result<ObjectKey, StoreError> {
    ObjectKey::new(&format!("{PREFIX}/{request_id}")).ok_or(StoreError::Unavailable)
}

#[cfg(test)]
mod tests;
