//! What the configuration says of the jobs, and the intervals of their life.

use std::time::Duration;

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
    /// Whether the work place belongs to this replica alone, so that no job found running at its
    /// start runs anywhere (JOB-2.3a, OPS-2.9).
    pub one_replica: bool,
    /// How often the replicas look at each other. No configuration changes it.
    pub times: JobTimes,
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
