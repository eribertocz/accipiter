//! The receipts kept in the durable place under their `request_id`, readable by the identity
//! that made the request only (API-4.2, ERR-1.7, OPS-2).
//!
//! Each receipt is one object, `receipts/<request_id>`, written "only if absent" (OPS-2.3). Its
//! content is two lines: the SHA-256 of the owner, in lower-case hexadecimal, and the compact
//! JWS of the receipt. The owner is kept only as that digest, so the durable place never holds
//! the identity in clear. Nothing here deletes: in 0.3.0 kept receipts are not deleted.

use std::fmt::Write as _;

use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::{
    ConditionalWrite, KeptReceipts, ObjectKey, ObjectStore, PortFuture, ReceiptOwner, StoreError,
};
use aws_lc_rs::digest::{SHA256, digest};

/// The prefix of the key of every kept receipt.
const PREFIX: &str = "receipts";

/// The receipts kept in a durable place.
#[derive(Debug)]
pub struct DurableReceipts<S> {
    store: S,
}

impl<S: ObjectStore> DurableReceipts<S> {
    /// The receipts kept in `store`, the durable place (OPS-2).
    pub const fn new(store: S) -> Self {
        Self { store }
    }

    async fn write(
        &self,
        request_id: RequestId,
        owner: &ReceiptOwner,
        receipt: &SignedReceipt,
    ) -> Result<(), StoreError> {
        let key = key(request_id)?;
        let content = format!("{}\n{}\n", owner_digest(owner), receipt.as_str());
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
        let Some(object) = self.store.read(&key(request_id)?).await? else {
            return Ok(None);
        };
        let text = String::from_utf8(object.bytes).map_err(|_| StoreError::Unavailable)?;
        let mut lines = text.lines();
        let (Some(stored_owner), Some(receipt)) = (lines.next(), lines.next()) else {
            return Err(StoreError::Unavailable);
        };
        if stored_owner != owner_digest(owner) {
            return Ok(None);
        }
        SignedReceipt::try_from(receipt.to_owned())
            .map(Some)
            .map_err(|_| StoreError::Unavailable)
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
}

/// The key of the receipt of `request_id`.
fn key(request_id: RequestId) -> Result<ObjectKey, StoreError> {
    ObjectKey::new(&format!("{PREFIX}/{request_id}")).ok_or(StoreError::Unavailable)
}

/// The SHA-256 of the issuer identifier and the subject, each preceded by its length, so that
/// no two owners share a digest.
fn owner_digest(owner: &ReceiptOwner) -> String {
    let mut input = Vec::new();
    for part in [owner.issuer_id.as_str(), owner.subject.as_str()] {
        let length = u64::try_from(part.len()).unwrap_or(u64::MAX);
        input.extend_from_slice(&length.to_be_bytes());
        input.extend_from_slice(part.as_bytes());
    }
    digest(&SHA256, &input)
        .as_ref()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[cfg(test)]
mod tests;
