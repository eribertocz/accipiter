//! The store of the jobs: what each one asks, its state and its stored result, sealed in the work
//! place that every replica shares (JOB-1.4a, JOB-2.2).
//!
//! A state is written only when nobody changed it since it was read, so that one replica runs a
//! job and a replica that lost it cannot end it (JOB-2.2a, JOB-2.3a). The parts of a result belong
//! to one run of its job.

mod record;

use std::collections::BTreeSet;

use accipiter_contracts::RequestId;

use crate::{PortFuture, StoreError, UtcTimestamp, Version};

pub use record::{
    ExportFormat, JobPhase, JobPin, JobPlace, JobRecord, JobRequest, JobRun, JobWork, Segment,
    StoredResult,
};

/// A job read from the store, with the version its next write is conditioned on.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundJob {
    /// Its state.
    pub record: JobRecord,
    /// The version of that state.
    pub version: Version,
}

/// Where the jobs are kept. What another key or another form sealed is absent (JOB-1.4a).
pub trait JobStore: Send + Sync {
    /// Writes the new job of `record`, which asks `request`, and gives the version of its state. A
    /// request of a batch that was refused before it could run asks nothing.
    ///
    /// # Errors
    ///
    /// [`StoreError::Full`] when the place would pass its cap; [`StoreError::Unavailable`] when it
    /// does not answer.
    fn create<'a>(
        &'a self,
        record: &'a JobRecord,
        request: Option<&'a JobRequest>,
    ) -> PortFuture<'a, Result<Version, StoreError>>;

    /// The identifier of every job.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place does not answer.
    fn list(&self) -> PortFuture<'_, Result<Vec<RequestId>, StoreError>>;

    /// The state of the job `job_id`.
    ///
    /// # Errors
    ///
    /// As [`Self::list`].
    fn find(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<FoundJob>, StoreError>>;

    /// What the job `job_id` asks.
    ///
    /// # Errors
    ///
    /// As [`Self::list`].
    fn request(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<JobRequest>, StoreError>>;

    /// Writes `record` over the state at `expected`, and gives its new version; `None`, with
    /// nothing written, when somebody changed the state meanwhile.
    ///
    /// # Errors
    ///
    /// As [`Self::create`].
    fn update<'a>(
        &'a self,
        record: &'a JobRecord,
        expected: &'a Version,
    ) -> PortFuture<'a, Result<Option<Version>, StoreError>>;

    /// Writes `part`, the one of `number` of the result of the run `run` of the job `job_id`.
    ///
    /// # Errors
    ///
    /// As [`Self::create`].
    fn write_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
        part: Vec<u8>,
    ) -> PortFuture<'_, Result<(), StoreError>>;

    /// The part of `number` of that run, verified whole (JOB-3.6); `None` when it is not there or
    /// is not what was written there.
    ///
    /// # Errors
    ///
    /// As [`Self::list`].
    fn read_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
    ) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>>;

    /// Removes every part that the runs of the job `job_id` stored, up to its run of number
    /// `run`: a later run may be storing its own meanwhile.
    ///
    /// # Errors
    ///
    /// As [`Self::list`].
    fn remove_result(&self, job_id: RequestId, run: u32) -> PortFuture<'_, Result<(), StoreError>>;

    /// Removes everything of the job `job_id`.
    ///
    /// # Errors
    ///
    /// As [`Self::list`].
    fn remove(&self, job_id: RequestId) -> PortFuture<'_, Result<(), StoreError>>;

    /// Removes what was last written before `before` and belongs to none of the jobs `known`: what
    /// another key sealed, and what a replica left halfway.
    ///
    /// # Errors
    ///
    /// As [`Self::list`].
    fn remove_strays<'a>(
        &'a self,
        known: &'a BTreeSet<RequestId>,
        before: UtcTimestamp,
    ) -> PortFuture<'a, Result<(), StoreError>>;
}
