//! The interface that keeps the status of each request and its cancellation mark in the
//! durable store, so that any replica answers for any request and cancels it (API-6.1, API-6.2,
//! OPS-1.3).

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::error::ErrorDocument;

use crate::{CancelledBy, Identity, IssuerId, PortFuture, StoreError, Subject, UtcTimestamp};

/// The identity a request belongs to: the issuer and the subject of its caller (IDN-2.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestOwner {
    /// The internal identifier of the issuer.
    pub issuer_id: IssuerId,
    /// The subject.
    pub subject: Subject,
}

impl RequestOwner {
    /// The owner of the requests of `identity`.
    #[must_use]
    pub fn of(identity: &Identity) -> Self {
        Self {
            issuer_id: identity.issuer_id.clone(),
            subject: identity.subject.clone(),
        }
    }
}

/// How a request that ended ended (API-6.1).
#[derive(Debug, Clone, PartialEq)]
pub enum RequestOutcome {
    /// `succeeded`: the result and its receipt were delivered.
    Succeeded,
    /// `failed`, with the error document that ended it.
    Failed(Box<ErrorDocument>),
    /// `cancelled`, with the error document `ACC_REC_CANCELLED` (REC-12.2).
    Cancelled(Box<ErrorDocument>),
}

/// The stage of a request (API-6.1).
#[derive(Debug, Clone, PartialEq)]
pub enum RequestState {
    /// `queued`: it waits for its turn in the queue of its lane (LIM-5).
    Queued {
        /// Its approximate position, from 1 (LIM-11.2).
        position: u64,
    },
    /// `running`.
    Running,
    /// Ended at `at`, by the injected clock, with `outcome`.
    Ended {
        /// How it ended.
        outcome: RequestOutcome,
        /// When it ended (API-6.4).
        at: UtcTimestamp,
    },
}

impl RequestState {
    /// The `status` of API-6.1: `queued`, `running`, `succeeded`, `failed` or `cancelled`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Queued { .. } => "queued",
            Self::Running => "running",
            Self::Ended { outcome, .. } => match outcome {
                RequestOutcome::Succeeded => "succeeded",
                RequestOutcome::Failed(_) => "failed",
                RequestOutcome::Cancelled(_) => "cancelled",
            },
        }
    }

    /// The error document of a request that failed or was cancelled; `None` otherwise.
    #[must_use]
    pub fn error(&self) -> Option<&ErrorDocument> {
        match self {
            Self::Ended {
                outcome: RequestOutcome::Failed(document) | RequestOutcome::Cancelled(document),
                ..
            } => Some(document),
            Self::Queued { .. }
            | Self::Running
            | Self::Ended {
                outcome: RequestOutcome::Succeeded,
                ..
            } => None,
        }
    }

    /// The `queue_position` of API-6.1: that of a request that waits, and `None` otherwise.
    #[must_use]
    pub const fn queue_position(&self) -> Option<u64> {
        match self {
            Self::Queued { position } => Some(*position),
            Self::Running | Self::Ended { .. } => None,
        }
    }

    /// When the request ended; `None` while it waits or runs.
    #[must_use]
    pub const fn ended_at(&self) -> Option<UtcTimestamp> {
        match self {
            Self::Queued { .. } | Self::Running => None,
            Self::Ended { at, .. } => Some(*at),
        }
    }
}

/// The status of one request (API-6.1).
#[derive(Debug, Clone, PartialEq)]
pub struct RequestStatus {
    /// The identifier of the request.
    pub request_id: RequestId,
    /// Its stage.
    pub state: RequestState,
    /// The rows delivered so far.
    pub rows_sent: u64,
    /// The result bytes delivered so far, as LIM-6.2 counts them.
    pub bytes_sent: u64,
}

/// Whether the identity that reads a status is the owner of its request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ownership {
    /// The reader made the request.
    Owner,
    /// Someone else made it.
    Other,
}

/// A status read from the store, with whether the reader owns its request.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundStatus {
    /// The status.
    pub status: RequestStatus,
    /// Whether the reader owns the request.
    pub ownership: Ownership,
}

/// Where the statuses of the requests and their cancellation marks are kept: the durable store
/// (API-6.1, API-6.2). Nothing kept here is deleted in 0.3.0; a status older than its retention
/// is no longer answered (API-6.4).
pub trait RequestStatuses: Send + Sync {
    /// Writes `status`, the status of a request of `owner`, over the one written before, and
    /// answers once the store confirms it.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when it is not written.
    fn write<'a>(
        &'a self,
        owner: &'a RequestOwner,
        status: &'a RequestStatus,
    ) -> PortFuture<'a, Result<(), StoreError>>;

    /// The status of the request `request_id`, if one is kept, and whether `reader` owns it.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    fn read<'a>(
        &'a self,
        request_id: RequestId,
        reader: &'a RequestOwner,
    ) -> PortFuture<'a, Result<Option<FoundStatus>, StoreError>>;

    /// Writes the cancellation mark of the request `request_id`, made by `by`. A mark already
    /// there is kept.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when it is not written.
    fn mark_cancelled(
        &self,
        request_id: RequestId,
        by: CancelledBy,
    ) -> PortFuture<'_, Result<(), StoreError>>;

    /// Who marked the request `request_id` as cancelled; `None` when it has no mark.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read.
    fn cancellation_mark(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<CancelledBy>, StoreError>>;
}
