//! What every replica does for the jobs of all: it looks at the queue every second, takes back
//! the jobs of a replica that went down, and removes every minute what is past its time
//! (JOB-2.2a, JOB-2.2b, JOB-2.3a, JOB-3.4, JOB-3.5).

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    CancelledBy, CurrentPublication, FoundJob, Identity, JobPhase, JobRecord, LimitRejection,
    Status, UtcTimestamp,
};

use super::super::{QueryPath, failures, records};
use super::board::{self, Again};
use super::{Jobs, after, background};

/// How long a job whose result expired keeps its status (JOB-2.6) **[Default]**.
pub(super) const EXPIRED_KEPT: Duration = Duration::from_hours(24);

/// How many looks pass between two in which every queued job is read again, when no worker
/// process is free.
const LOOKS: u32 = 10;

/// Looks at the jobs of all every second, and when one may be taken (JOB-2.2a), until the replica
/// stops: a job is never left half taken.
pub(super) async fn look(path: Arc<QueryPath>, jobs: Arc<Jobs>) {
    if jobs.settings.one_replica && jobs.refresh(Again::All).await.is_ok() {
        for (found, _) in jobs.board.all(jobs.clock.now_monotonic()) {
            path.interrupt_job(&jobs, &found).await;
        }
    }
    let mut stopping = jobs.stopping.subscribe();
    let mut looks = 0_u32;
    while !*jobs.stopping.borrow() {
        // A store that does not answer is asked again at the next look.
        if jobs.look(looks.is_multiple_of(LOOKS)).await.is_ok() {
            path.take_back(&jobs).await;
            while path.take_next(&jobs).await {}
        }
        looks = looks.wrapping_add(1);
        tokio::select! {
            () = jobs.work.notified() => {}
            () = tokio::time::sleep(jobs.settings.times.look) => {}
            () = async { drop(stopping.wait_for(|stopping| *stopping).await) } => {}
        }
    }
}

/// Removes every minute what is past its time.
pub(super) async fn remove(path: Arc<QueryPath>, jobs: Arc<Jobs>) {
    loop {
        if jobs.refresh(Again::All).await.is_ok() {
            let publication = path.components.publication.as_ref();
            jobs.remove_expired(publication).await;
            path.withdraw_queued(&jobs, publication).await;
        }
        tokio::time::sleep(jobs.settings.times.pass).await;
    }
}

impl Jobs {
    /// Reads the jobs again: those queued too when one of them may run now, or when `all`.
    async fn look(&self, all: bool) -> Result<(), accipiter_ports::StoreError> {
        let may_run = self.is_free() && !board::queue(&self.board.records()).is_empty();
        let again = if all || may_run {
            Again::Queued
        } else {
            Again::Running
        };
        self.refresh(again).await
    }

    /// Removes the results past their time or whose publication was withdrawn, the jobs that are
    /// no longer listed, and what belongs to no job.
    pub(super) async fn remove_expired(&self, publication: &dyn CurrentPublication) {
        let now = self.clock.now_utc();
        for (found, _) in self.board.all(self.clock.now_monotonic()) {
            if let JobPhase::Succeeded { .. } = &found.record.phase
                && publication.is_withdrawn(&found.record.manifest_id)
            {
                let code = ErrorCode::SesPublicationWithdrawn;
                self.withdraw_result(found.record.job_id, code).await;
            } else {
                // What the store does not take now is left to the next pass.
                let _ = self.remove_past(&found, now).await;
            }
        }
        let longest = self.settings.result_ttl + EXPIRED_KEPT + EXPIRED_KEPT;
        let before = after(now, Duration::ZERO).unix_nanoseconds()
            - i128::try_from(longest.as_nanos()).unwrap_or(i128::MAX);
        let before = UtcTimestamp::from_unix_nanoseconds(before);
        let _ = self.store.remove_strays(&self.board.known(), before).await;
    }

    /// Removes of the job `found` what is past its time at `now`.
    async fn remove_past(
        &self,
        found: &FoundJob,
        now: UtcTimestamp,
    ) -> Result<(), accipiter_ports::StoreError> {
        let job_id = found.record.job_id;
        let ttl = self.settings.result_ttl;
        match &found.record.phase {
            JobPhase::Succeeded {
                started_at,
                finished_at,
                result,
                read_until,
            } if result.expires_at <= now => {
                let read_until = read_until.filter(|until| *until > now);
                let phase = JobPhase::Expired {
                    started_at: *started_at,
                    finished_at: *finished_at,
                    expired_at: now,
                    read_until,
                    code: ErrorCode::JobExpired,
                };
                if self.replace(found, phase).await? && read_until.is_none() {
                    self.store.remove_result(job_id, found.record.runs).await?;
                }
                Ok(())
            }
            JobPhase::Stopped { finished_at, .. } if after(*finished_at, ttl) <= now => {
                self.store.remove(job_id).await
            }
            JobPhase::Expired { expired_at, .. } if after(*expired_at, EXPIRED_KEPT) <= now => {
                self.store.remove(job_id).await
            }
            // Nobody reads the result any more.
            JobPhase::Expired {
                read_until: Some(until),
                ..
            } if *until <= now => {
                let mut phase = found.record.phase.clone();
                if let JobPhase::Expired { read_until, .. } = &mut phase {
                    *read_until = None;
                }
                if self.replace(found, phase).await? {
                    self.store.remove_result(job_id, found.record.runs).await?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

impl QueryPath {
    /// Takes back the jobs that nobody renews, and ends those that waited too long.
    async fn take_back(&self, jobs: &Arc<Jobs>) {
        let now = jobs.clock.now_utc();
        for (found, unchanged) in jobs.board.all(jobs.clock.now_monotonic()) {
            let job_id = found.record.job_id;
            match &found.record.phase {
                JobPhase::Running(_)
                    if unchanged >= jobs.settings.times.interrupted_after
                        && !jobs.own.borrow().contains(&job_id) =>
                {
                    self.interrupt_job(jobs, &found).await;
                }
                JobPhase::Queued { since } if after(*since, jobs.settings.queue_wait) <= now => {
                    let rejection = LimitRejection::QueueTimeout {
                        retry_after_seconds: jobs.queue_retry_seconds(),
                    };
                    let document = failures::limit(rejection, job_id);
                    self.stop_waiting(jobs, &found, document, None).await;
                }
                _ => {}
            }
        }
    }

    /// Takes the next job, if a worker process is free and there is one; whether another may be
    /// taken.
    async fn take_next(self: &Arc<Self>, jobs: &Arc<Jobs>) -> bool {
        if !jobs.is_free() {
            return false;
        }
        let records = jobs.board.records();
        let Some(next) = board::next(&records, jobs.settings.max_concurrent_per_user) else {
            return false;
        };
        // Another replica may have taken it since it was read.
        match jobs.store.find(next).await {
            Ok(Some(found)) if matches!(found.record.phase, JobPhase::Queued { .. }) => {
                jobs.saw(found.clone());
                self.take_job(jobs, found).await || jobs.look(true).await.is_ok()
            }
            Ok(Some(found)) => {
                jobs.saw(found);
                true
            }
            Ok(None) => jobs.look(true).await.is_ok(),
            Err(_) => false,
        }
    }

    /// Ends the run of `found`, whose replica went down: the job returns to the queue, or fails
    /// when it was interrupted too often (JOB-2.3), or ends cancelled when its owner asked it.
    async fn interrupt_job(&self, jobs: &Arc<Jobs>, found: &FoundJob) {
        let JobPhase::Running(run) = &found.record.phase else {
            return;
        };
        let job_id = found.record.job_id;
        let now = jobs.clock.now_utc();
        let marked = self.components.statuses.cancellation_mark(job_id).await;
        let interruptions = found.record.interruptions.saturating_add(1);
        let ends = |code, cancelled| JobPhase::Stopped {
            started_at: Some(run.started_at),
            finished_at: now,
            cancelled,
            error: Box::new(failures::code(code, job_id)),
        };
        let (phase, status) = match marked {
            Ok(Some(by)) => {
                let code = ErrorCode::RecCancelled;
                let status = cancelled(by);
                (ends(code, true), Some(status))
            }
            _ if interruptions > jobs.settings.requeue_on_interruption => {
                let phase = ends(ErrorCode::JobInterrupted, false);
                let code = ErrorCode::JobInterrupted.text().into();
                (phase, Some(Status::Error { code }))
            }
            _ => (JobPhase::Queued { since: now }, None),
        };
        let record = JobRecord {
            interruptions,
            phase,
            ..found.record.clone()
        };
        let Ok(Some(_)) = jobs.write(record, &found.version).await else {
            return;
        };
        if let Some(status) = status {
            self.record_unfinished(jobs, found, status).await;
        }
        let _ = jobs.store.remove_result(job_id, found.record.runs).await;
    }

    /// Ends the queued job `found` with `document`, cancelled by `by` if somebody did: it never
    /// ran, and has only its end record (JOB-1.2a). Whether nobody had taken it meanwhile.
    pub(super) async fn stop_waiting(
        &self,
        jobs: &Arc<Jobs>,
        found: &FoundJob,
        document: ErrorDocument,
        by: Option<CancelledBy>,
    ) -> bool {
        let status = match by {
            Some(by) => cancelled(by),
            None => records::error_status(&document),
        };
        let phase = JobPhase::Stopped {
            started_at: None,
            finished_at: jobs.clock.now_utc(),
            cancelled: by.is_some(),
            error: Box::new(document),
        };
        let stopped = matches!(jobs.replace(found, phase).await, Ok(true));
        if stopped {
            self.record_unfinished(jobs, found, status).await;
        }
        stopped
    }

    /// Ends the queued jobs whose publication was withdrawn (JOB-3.5).
    async fn withdraw_queued(&self, jobs: &Arc<Jobs>, publication: &dyn CurrentPublication) {
        for (found, _) in jobs.board.all(jobs.clock.now_monotonic()) {
            let record = &found.record;
            if matches!(record.phase, JobPhase::Queued { .. })
                && publication.is_withdrawn(&record.manifest_id)
            {
                let document = failures::code(ErrorCode::SesPublicationWithdrawn, record.job_id);
                self.stop_waiting(jobs, &found, document, None).await;
            }
        }
    }

    /// The end record of the job `found`, which no run ends.
    async fn record_unfinished(&self, jobs: &Arc<Jobs>, found: &FoundJob, status: Status) {
        let job_id = found.record.job_id;
        let Ok(Some(request)) = jobs.store.request(job_id).await else {
            return;
        };
        let identity = Identity {
            lane: background(),
            ..request.identity
        };
        let received = self.received(job_id, request.door, Purpose::Query);
        let mut context = records::context(&received, Some(&identity));
        context.session_id = request.pin.session_id;
        let event = records::rejection(&received, context, status, Vec::new());
        self.record_quietly(&event).await;
    }
}

/// The status of a job that `by` cancelled (REC-12.2).
fn cancelled(by: CancelledBy) -> Status {
    Status::Cancelled {
        code: ErrorCode::RecCancelled.text().into(),
        by,
    }
}
