//! The interface that keeps the signed receipt of a request in the durable store and reads it
//! back, by its `request_id`, for the identity that made the request only (API-4.2, ERR-1.7).

use accipiter_contracts::{RequestId, SignedReceipt};

use crate::{Identity, IssuerId, PortFuture, StoreError, Subject};

/// The identity a kept receipt belongs to: the issuer and the subject of the request
/// (IDN-2.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptOwner {
    /// The internal identifier of the issuer.
    pub issuer_id: IssuerId,
    /// The subject.
    pub subject: Subject,
}

impl ReceiptOwner {
    /// The owner of the receipts of `identity`.
    #[must_use]
    pub fn of(identity: &Identity) -> Self {
        Self {
            issuer_id: identity.issuer_id.clone(),
            subject: identity.subject.clone(),
        }
    }
}

/// Where the signed receipts of the results are kept (RCP-5.1, API-4.2). Nothing here deletes:
/// the expiry of the audit log deletes a receipt with the start record of its request
/// (RCP-5.1a).
pub trait KeptReceipts: Send + Sync {
    /// Keeps `receipt`, the receipt of the request `request_id` of `owner`, and answers once the
    /// store confirms it.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when it is not kept.
    fn keep<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>>;

    /// Keeps `receipt` as [`Self::keep`], in the place of the one that an earlier run of the same
    /// request kept: a job that was interrupted runs again under its identifier (JOB-1.2a,
    /// JOB-2.3).
    ///
    /// # Errors
    ///
    /// [`StoreError`] when it is not kept, and when the one there is of someone else.
    fn keep_again<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>>;

    /// The receipt of the request `request_id` when `owner` made it; `None` when there is no
    /// such receipt or it belongs to someone else, which are indistinguishable (ERR-1.7).
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    fn find<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
    ) -> PortFuture<'a, Result<Option<SignedReceipt>, StoreError>>;

    /// The receipt of the request `request_id`, whoever made it, for an auditor (RCP-6.4a,
    /// RCP-6.7a); `None` when there is no such receipt.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    fn find_any(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<SignedReceipt>, StoreError>>;
}
