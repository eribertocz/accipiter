//! The idempotency keys of the requests, kept in the work place so that every replica knows them
//! (REC-10.3b).

use accipiter_contracts::{IdempotencyKey, RequestId};

use crate::{PortFuture, RequestOwner, StoreError, UtcTimestamp};

/// An idempotency key with the identity it belongs to (REC-10.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyOwner {
    /// Whose key it is.
    pub owner: RequestOwner,
    /// The key.
    pub key: IdempotencyKey,
}

/// What became of the request that took a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStage {
    /// It is in progress.
    InProgress,
    /// It ended with its result.
    Ended,
    /// It created the job of its own identifier.
    Job,
}

/// A request that takes a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyClaim<'a> {
    /// The key.
    pub key: &'a KeyOwner,
    /// The canonical form of the request, without its key (REC-10.5). It is never kept: only its
    /// keyed digest is.
    pub content: &'a str,
    /// The request.
    pub request_id: RequestId,
    /// The instant of the claim.
    pub now: UtcTimestamp,
}

/// The request that holds a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptKey {
    /// Its identifier.
    pub request_id: RequestId,
    /// What became of it.
    pub stage: KeyStage,
}

/// The answer to a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claimed {
    /// The key was free: the request holds it now.
    First,
    /// Another request with the same content holds it.
    Held(KeptKey),
    /// A request with other content holds it (REC-10.4).
    Conflict,
}

/// Where the keys are kept. Neither a key nor a request can be read from what is kept.
pub trait IdempotencyKeys: Send + Sync {
    /// Takes the key of `claim` if it is free: never used, or used more than 24 hours ago
    /// (REC-10.6).
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store does not answer.
    fn claim<'a>(&'a self, claim: &'a KeyClaim<'a>) -> PortFuture<'a, Result<Claimed, StoreError>>;

    /// Takes the key of `claim` from the request `holder`, which ended or stopped answering.
    /// Whether it did: another request may have done it before.
    ///
    /// # Errors
    ///
    /// As [`Self::claim`].
    fn take_over<'a>(
        &'a self,
        claim: &'a KeyClaim<'a>,
        holder: RequestId,
    ) -> PortFuture<'a, Result<bool, StoreError>>;

    /// Writes that the request `holder`, which holds `key`, is at `stage`; without one, it failed
    /// or was cancelled and frees its key (REC-10.3a). A key that another request holds stays.
    ///
    /// # Errors
    ///
    /// As [`Self::claim`].
    fn settle<'a>(
        &'a self,
        key: &'a KeyOwner,
        holder: RequestId,
        stage: Option<KeyStage>,
    ) -> PortFuture<'a, Result<(), StoreError>>;
}
