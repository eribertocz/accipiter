//! What is kept of a job: what it asks, which never changes, and its state (JOB-1.2, JOB-2.1).

use std::num::NonZeroU64;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::{JobKind, JobState};
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::{RequestId, Uuid};

use crate::{Identity, ManifestId, ModelVersion, RequestOwner, UtcTimestamp};

/// What a job asks and who created it. It never changes (JOB-1.2).
#[derive(Debug, Clone, PartialEq)]
pub struct JobRequest {
    /// The identity of the token that created it, in the lane of its caller.
    pub identity: Identity,
    /// The door that received it.
    pub door: Door,
    /// The request, without its ticket and its idempotency key.
    pub request: Request,
    /// What it pinned.
    pub pin: JobPin,
}

/// What a job pinned when it was created (JOB-1.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobPin {
    /// The session of the ticket, if the request presented one.
    pub session_id: Option<Uuid>,
    /// Whether that session is a session in the past.
    pub past_session: bool,
    /// The model version.
    pub model: ModelVersion,
    /// The publication.
    pub manifest_id: ManifestId,
    /// The reference time.
    pub reference_time: String,
    /// The time zone.
    pub time_zone: String,
}

/// The form of an exported file (JOB-5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// An Apache Parquet file.
    Parquet,
    /// An Arrow IPC file.
    Arrow,
}

/// What a job computes its result for, which says how the result is stored and who delivers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobWork {
    /// A background query (JOB-4).
    Query,
    /// An export to a file (JOB-5).
    Export(ExportFormat),
    /// A set of pages of at most these rows each (JOB-6).
    Pages(NonZeroU64),
    /// A request of a batch (API-5), which is no job for a client.
    Batch,
}

impl JobWork {
    /// The kind that a client sees.
    #[must_use]
    pub const fn kind(self) -> JobKind {
        match self {
            Self::Query | Self::Batch => JobKind::Query,
            Self::Export(_) => JobKind::Export,
            Self::Pages(_) => JobKind::Pages,
        }
    }

    /// Whether it waits for a worker process of the lane `background`. A request of a batch waits
    /// for a simultaneous request of its user instead, and runs in the lane of its caller
    /// (API-5.1a).
    #[must_use]
    pub const fn waits_in_background(self) -> bool {
        !matches!(self, Self::Batch)
    }
}

/// The lane in which a replica runs a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobPlace {
    /// The lane `background`.
    Background,
    /// The lane of its caller: a request of a batch (API-5.1a), and a set of pages while the
    /// request that creates it runs (JOB-6.2a).
    Caller,
}

/// The state of a job, as the replicas share it.
#[derive(Debug, Clone, PartialEq)]
pub struct JobRecord {
    /// Its identifier: the `request_id` of the request that created it (JOB-1.2a).
    pub job_id: RequestId,
    /// What its result is for.
    pub work: JobWork,
    /// Whose job it is.
    pub owner: RequestOwner,
    /// When it was created.
    pub created_at: UtcTimestamp,
    /// The publication it pinned, for its withdrawal (JOB-3.5). `None` for a request of a batch
    /// that was refused before it pinned one.
    pub manifest_id: Option<ManifestId>,
    /// How many times a replica took it.
    pub runs: u32,
    /// How many of those were interrupted (JOB-2.3).
    pub interruptions: u32,
    /// Where it is in its life.
    pub phase: JobPhase,
}

/// Where a job is in its life, with what only that state has (JOB-2.1).
#[derive(Debug, Clone, PartialEq)]
pub enum JobPhase {
    /// It waits since `since`.
    Queued {
        /// When it began to wait.
        since: UtcTimestamp,
    },
    /// A replica runs it.
    Running(JobRun),
    /// It ended with its result.
    Succeeded {
        /// When it started.
        started_at: UtcTimestamp,
        /// When it ended.
        finished_at: UtcTimestamp,
        /// Its result.
        result: StoredResult,
        /// Until when a replica reads the result: it is not removed for its age before
        /// (JOB-3.4).
        read_until: Option<UtcTimestamp>,
    },
    /// It failed or was cancelled.
    Stopped {
        /// When it started, if it did.
        started_at: Option<UtcTimestamp>,
        /// When it ended.
        finished_at: UtcTimestamp,
        /// Whether it was cancelled.
        cancelled: bool,
        /// Its error.
        error: Box<ErrorDocument>,
    },
    /// Its result is no longer there.
    Expired {
        /// When it started.
        started_at: UtcTimestamp,
        /// When it ended.
        finished_at: UtcTimestamp,
        /// When it expired.
        expired_at: UtcTimestamp,
        /// Until when a replica reads the result that remains to be removed; `None` once it was.
        read_until: Option<UtcTimestamp>,
        /// What a collection answers.
        code: ErrorCode,
    },
}

/// A job that a replica runs, as it last renewed it (JOB-2.3a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobRun {
    /// The lane in which it runs.
    pub place: JobPlace,
    /// When it started.
    pub started_at: UtcTimestamp,
    /// How many times the replica wrote this state since it took the job.
    pub renewals: u64,
    /// The rows computed so far.
    pub rows: u64,
    /// The bytes that its stored parts take.
    pub stored_bytes: u64,
}

/// A run of consecutive parts of a set of pages that is read by itself: an Arrow IPC stream with
/// some of the rows of the result (JOB-6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// Its parts.
    pub parts: u64,
    /// Its rows.
    pub rows: u64,
}

/// The stored result of a job (JOB-1.4a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredResult {
    /// The run that stored it.
    pub run: u32,
    /// Its parts.
    pub parts: u64,
    /// The bytes that they take.
    pub stored_bytes: u64,
    /// Its rows.
    pub rows: u64,
    /// Its bytes, as LIM-6.2 counts them.
    pub bytes: u64,
    /// Its fingerprint (RCP-3).
    pub fingerprint: String,
    /// When the executor delivered its last batch (RCP-2.2).
    pub computed_at: UtcTimestamp,
    /// The `plan_hash` of the plan that computed it.
    pub plan_hash: String,
    /// The `cache_key.key` of that plan (JOB-3.2).
    pub cache_key: String,
    /// The version of the engine that computed it, which every receipt of it states.
    pub engine_version: String,
    /// When it expires (JOB-3.4).
    pub expires_at: UtcTimestamp,
    /// The segments of a set of pages, in order, which hold all its parts; empty for any other
    /// result.
    pub segments: Vec<Segment>,
}

impl JobRecord {
    /// Whether it is in the queue of the lane `background` (JOB-2.2a).
    #[must_use]
    pub const fn is_queued_in_background(&self) -> bool {
        matches!(self.phase, JobPhase::Queued { .. }) && self.work.waits_in_background()
    }

    /// Whether it runs in the lane `background`.
    #[must_use]
    pub const fn runs_in_background(&self) -> bool {
        matches!(
            self.phase,
            JobPhase::Running(JobRun {
                place: JobPlace::Background,
                ..
            })
        )
    }
}

impl JobPhase {
    /// The state that a client sees (JOB-2.1).
    #[must_use]
    pub const fn state(&self) -> JobState {
        match self {
            Self::Queued { .. } => JobState::Queued,
            Self::Running(_) => JobState::Running,
            Self::Succeeded { .. } => JobState::Succeeded,
            Self::Stopped {
                cancelled: false, ..
            } => JobState::Failed,
            Self::Stopped {
                cancelled: true, ..
            } => JobState::Cancelled,
            Self::Expired { .. } => JobState::Expired,
        }
    }

    /// When the job started and when it ended, as far as it did.
    #[must_use]
    pub const fn times(&self) -> (Option<UtcTimestamp>, Option<UtcTimestamp>) {
        match self {
            Self::Queued { .. } => (None, None),
            Self::Running(run) => (Some(run.started_at), None),
            Self::Stopped {
                started_at,
                finished_at,
                ..
            } => (*started_at, Some(*finished_at)),
            Self::Succeeded {
                started_at,
                finished_at,
                ..
            }
            | Self::Expired {
                started_at,
                finished_at,
                ..
            } => (Some(*started_at), Some(*finished_at)),
        }
    }

    /// Whether the job ended.
    #[must_use]
    pub const fn is_final(&self) -> bool {
        !matches!(self, Self::Queued { .. } | Self::Running(_))
    }

    /// The bytes that its stored result takes now.
    #[must_use]
    pub const fn stored_bytes(&self) -> u64 {
        match self {
            Self::Running(run) => run.stored_bytes,
            Self::Succeeded { result, .. } => result.stored_bytes,
            Self::Queued { .. } | Self::Stopped { .. } | Self::Expired { .. } => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_2_1_the_last_four_states_are_final() {
        let at = UtcTimestamp::from_unix_nanoseconds(0);
        let run = JobRun {
            place: JobPlace::Background,
            started_at: at,
            renewals: 0,
            rows: 0,
            stored_bytes: 7,
        };
        assert!(!JobPhase::Queued { since: at }.is_final());
        assert!(!JobPhase::Running(run).is_final());
        assert_eq!(JobPhase::Running(run).stored_bytes(), 7);
        let expired = JobPhase::Expired {
            started_at: at,
            finished_at: at,
            expired_at: at,
            read_until: None,
            code: ErrorCode::JobExpired,
        };
        assert!(expired.is_final());
        assert_eq!(expired.state(), JobState::Expired);
        assert_eq!(expired.stored_bytes(), 0);
    }
}
