//! What the configuration says of the jobs, the exports, the sets of pages and the batches, and
//! the intervals of their life.

use std::time::Duration;

use accipiter_ports::{ByteSize, JobWork};

/// The jobs of an installation: `[jobs]` and `[limits.lanes.background]` of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobSettings {
    /// How long a result is kept after its job ends, `result_ttl_seconds` (JOB-3.4).
    pub result_ttl: Duration,
    /// The jobs of a user that run at once, `max_concurrent_per_user` (JOB-2.2a).
    pub max_concurrent_per_user: u64,
    /// `max_stored_bytes_per_user` (JOB-1.4).
    pub max_stored_bytes_per_user: u64,
    /// `max_stored_bytes_total` (JOB-1.4).
    pub max_stored_bytes_total: u64,
    /// How many times an interrupted job returns to the queue, `requeue_on_interruption`
    /// (JOB-2.3).
    pub requeue_on_interruption: u32,
    /// The longest a status request waits, `status_wait_max_seconds` (JOB-2.5).
    pub status_wait_max: Duration,
    /// The worker processes of the lane `background` of a replica.
    pub workers: u64,
    /// The most jobs queued, over all the replicas (JOB-2.2b).
    pub queue_length: u64,
    /// The longest a job waits in the queue (JOB-2.2b).
    pub queue_wait: Duration,
    /// `[jobs.exports]`.
    pub exports: ExportSettings,
    /// `[jobs.pages]`.
    pub pages: PageSettings,
    /// What `[doors.api]` says of the batches.
    pub batches: BatchSettings,
    /// Whether the work place belongs to this replica alone, so that no job found running at its
    /// start runs anywhere (JOB-2.3a, OPS-2.9).
    pub one_replica: bool,
    /// How often the replicas look at each other. No configuration changes it.
    pub times: JobTimes,
}

/// The exports of an installation: `[jobs.exports]` of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportSettings {
    /// Whether the exports to Parquet are offered, by `formats` (JOB-5.2).
    pub parquet: bool,
    /// Whether the exports to an Arrow file are offered, by `formats` (JOB-5.2).
    pub arrow: bool,
    /// The most rows of an export, `max_rows` (JOB-5.5).
    pub max_rows: u64,
    /// The most bytes of its result, `max_bytes` (JOB-5.5).
    pub max_bytes: u64,
    /// How long a file is kept after its job ends, `file_ttl_seconds`.
    pub file_ttl: Duration,
}

/// The sets of pages of an installation: `[jobs.pages]` of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSettings {
    /// The most rows of a page, `max_page_rows` (JOB-6.4).
    pub max_page_rows: u64,
    /// How long a set is kept since its last page was delivered, `idle_ttl_seconds` (JOB-6.6).
    pub idle_ttl: Duration,
    /// How long a set is kept since it was created, `max_ttl_seconds` (JOB-6.6).
    pub max_ttl: Duration,
}

/// The batches of an installation (API-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchSettings {
    /// The most requests of a batch, `batch_max_requests` (API-5.1).
    pub max_requests: usize,
    /// How long the result of one is kept after its end, `batch_result_ttl_seconds` (API-5.4).
    pub result_ttl: Duration,
}

impl Default for BatchSettings {
    fn default() -> Self {
        Self {
            max_requests: 50,
            result_ttl: Duration::from_mins(5),
        }
    }
}

impl JobSettings {
    /// The most rows and bytes of the result of `work`, when it has its own (JOB-5.5).
    pub(super) fn most(&self, work: JobWork) -> Option<(u64, ByteSize)> {
        let exports = &self.exports;
        matches!(work, JobWork::Export(_))
            .then(|| (exports.max_rows, ByteSize::new(exports.max_bytes)))
    }

    /// How long a job of `work` that ended without a result is kept.
    pub(super) const fn stopped_ttl(&self, work: JobWork) -> Duration {
        match work {
            JobWork::Batch => self.batches.result_ttl,
            _ => self.result_ttl,
        }
    }
}

/// The intervals of the life of the jobs (JOB-2.2a, JOB-2.3a, JOB-3.4) **[Default]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobTimes {
    /// How often the queue is looked at.
    pub look: Duration,
    /// How often a replica renews the state of a job it runs.
    pub renew: Duration,
    /// How long a job whose state nobody renewed is taken as running.
    pub interrupted_after: Duration,
    /// How long a replica goes on with a job whose state it cannot renew.
    pub lost_after: Duration,
    /// How often what is past its time is removed.
    pub pass: Duration,
}

impl Default for JobTimes {
    fn default() -> Self {
        Self {
            look: Duration::from_secs(1),
            renew: Duration::from_secs(10),
            interrupted_after: Duration::from_mins(1),
            lost_after: Duration::from_secs(30),
            pass: Duration::from_mins(1),
        }
    }
}
