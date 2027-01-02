//! What a replica knows of every job: the last state it read of each, and when it first read it,
//! from which it learns that nobody renews it any more (JOB-2.3a), who runs next (JOB-2.2a) and
//! what each user stores (JOB-1.4).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    FoundJob, JobPhase, JobRecord, MonotonicInstant, RequestOwner, StoreError, UtcTimestamp,
};
use tokio::task::JoinSet;

use super::Jobs;

/// The states read at once.
const READS: usize = 16;

/// The jobs seen.
#[derive(Default)]
pub(super) struct Board(Mutex<BTreeMap<RequestId, Option<Seen>>>);

/// A state, since when it is the same.
#[derive(Clone)]
struct Seen {
    job: FoundJob,
    since: MonotonicInstant,
}

/// Which of the jobs already seen are read again. One never seen always is, and so is one that
/// runs.
#[derive(Clone, Copy)]
pub(super) enum Again<'a> {
    /// No other.
    Running,
    /// Those queued too.
    Queued,
    /// Those of this user too.
    Of(&'a RequestOwner),
    /// All.
    All,
}

impl Again<'_> {
    fn reads(self, record: &JobRecord) -> bool {
        match (&record.phase, self) {
            (JobPhase::Running(_), _)
            | (_, Again::All)
            | (JobPhase::Queued { .. }, Again::Queued) => true,
            (_, Again::Of(owner)) => record.owner == *owner,
            _ => false,
        }
    }
}

/// What a user has now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) running: u64,
    pub(super) stored_bytes: u64,
}

impl Board {
    fn jobs(&self) -> MutexGuard<'_, BTreeMap<RequestId, Option<Seen>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps `job`, read at `now`.
    pub(super) fn put(&self, job: FoundJob, now: MonotonicInstant) {
        let mut jobs = self.jobs();
        let seen = jobs.entry(job.record.job_id).or_default();
        if seen
            .as_ref()
            .is_none_or(|seen| seen.job.version != job.version)
        {
            *seen = Some(Seen { job, since: now });
        }
    }

    /// Every job, and for how long its state was the same at `now`.
    pub(super) fn all(&self, now: MonotonicInstant) -> Vec<(FoundJob, Duration)> {
        let jobs = self.jobs();
        let seen = jobs.values().flatten();
        seen.map(|seen| (seen.job.clone(), now.duration_since(seen.since)))
            .collect()
    }

    /// The state of every job.
    pub(super) fn records(&self) -> Vec<JobRecord> {
        let jobs = self.jobs();
        let seen = jobs.values().flatten();
        seen.map(|seen| seen.job.record.clone()).collect()
    }

    /// Whether the job `job_id` ended, as far as this replica knows.
    pub(super) fn is_final(&self, job_id: RequestId) -> bool {
        let jobs = self.jobs();
        let seen = jobs.get(&job_id).and_then(Option::as_ref);
        seen.is_some_and(|seen| seen.job.record.phase.is_final())
    }

    /// The identifier of every job whose state this replica can read.
    pub(super) fn known(&self) -> BTreeSet<RequestId> {
        let jobs = self.jobs();
        let readable = jobs.iter().filter(|(_, seen)| seen.is_some());
        readable.map(|(job_id, _)| *job_id).collect()
    }

    /// Keeps only the jobs `listed`, and gives those of them to read.
    fn to_read(&self, listed: &BTreeSet<RequestId>, again: Again<'_>) -> Vec<RequestId> {
        let mut jobs = self.jobs();
        jobs.retain(|job_id, _| listed.contains(job_id));
        let is_read = |job_id: &&RequestId| match jobs.get(*job_id) {
            None => true,
            // Nobody can read it with this key: it is absent (JOB-1.4a).
            Some(None) => matches!(again, Again::All),
            Some(Some(seen)) => again.reads(&seen.job.record),
        };
        listed.iter().filter(is_read).copied().collect()
    }

    fn unreadable(&self, job_id: RequestId) {
        self.jobs().insert(job_id, None);
    }
}

/// What the users of `records` have, those equal to `owner` or all.
pub(super) fn held<'a>(
    records: impl IntoIterator<Item = &'a JobRecord>,
    owner: Option<&RequestOwner>,
) -> Held {
    let mut held = Held::default();
    for record in records {
        if owner.is_none_or(|owner| record.owner == *owner) {
            held.running += u64::from(record.runs_in_background());
            held.stored_bytes = held
                .stored_bytes
                .saturating_add(record.phase.stored_bytes());
        }
    }
    held
}

/// A job by its age.
type Aged = (UtcTimestamp, RequestId);

/// The job that runs next: the oldest one of the user with the fewest jobs running, and between
/// two such users that of the oldest job; no user has more than `per_user` running (JOB-2.2a).
pub(super) fn next(records: &[JobRecord], per_user: u64) -> Option<RequestId> {
    let mut users: BTreeMap<(&str, &str), (u64, Option<Aged>)> = BTreeMap::new();
    for record in records {
        let owner = (
            record.owner.issuer_id.as_str(),
            record.owner.subject.as_str(),
        );
        let (running, oldest) = users.entry(owner).or_default();
        if record.runs_in_background() {
            *running += 1;
        } else if record.is_queued_in_background() {
            let job = (record.created_at, record.job_id);
            *oldest = Some(oldest.map_or(job, |oldest| oldest.min(job)));
        }
    }
    let candidates = users
        .into_values()
        .filter(|(running, _)| *running < per_user);
    let next = candidates.filter_map(|(running, oldest)| Some((running, oldest?)));
    next.min().map(|(_, (_, job_id))| job_id)
}

/// The queued jobs of `records`, the oldest first.
pub(super) fn queue(records: &[JobRecord]) -> Vec<RequestId> {
    oldest_first(records, JobRecord::is_queued_in_background)
}

/// The requests of batches of `records` that wait for their turn, the oldest first (API-5.1a).
pub(super) fn waiting(records: &[JobRecord]) -> Vec<RequestId> {
    oldest_first(records, |record| {
        matches!(record.phase, JobPhase::Queued { .. }) && !record.work.waits_in_background()
    })
}

/// Those of `records` that `is_one`, the oldest first.
fn oldest_first(records: &[JobRecord], is_one: fn(&JobRecord) -> bool) -> Vec<RequestId> {
    let mut queued: Vec<_> = records
        .iter()
        .filter(|record| is_one(record))
        .map(|record| (record.created_at, record.job_id))
        .collect();
    queued.sort_unstable();
    queued.into_iter().map(|(_, job_id)| job_id).collect()
}

impl Jobs {
    /// Reads what the store has: which jobs there are, those never seen, those that run and those
    /// of `again`.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store does not answer.
    pub(super) async fn refresh(&self, again: Again<'_>) -> Result<(), StoreError> {
        let listed: BTreeSet<RequestId> = self.store.list().await?.into_iter().collect();
        let mut waiting = self.board.to_read(&listed, again).into_iter();
        let mut reading = JoinSet::new();
        loop {
            while reading.len() < READS
                && let Some(job_id) = waiting.next()
            {
                let store = std::sync::Arc::clone(&self.store);
                reading.spawn(async move { (job_id, store.find(job_id).await) });
            }
            let Some(read) = reading.join_next().await else {
                return Ok(());
            };
            let (job_id, found) = read.map_err(|_| StoreError::Unavailable)?;
            match found? {
                Some(job) => self.saw(job),
                None => self.board.unreadable(job_id),
            }
        }
    }
}

#[cfg(test)]
mod tests;
