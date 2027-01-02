//! A query that becomes a job (REC-8.4, JOB-4.3, JOB-4.3a), while no byte of its result left.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use accipiter_contracts::codes::ExecutionCode;
use accipiter_contracts::documents::job::Job;
use accipiter_ports::{ExecutionFailure, JobWork, Scope};

use super::super::admission::Admitted;
use super::super::progress::Progress;
use super::super::sharing::Failure;
use super::Jobs;
use super::creation::NewJob;

/// What a query became.
pub(in crate::query) type Moved = Box<Job>;

/// Whether the answer of a request left: its door and its delivery agree in one step, so that no
/// result begins for a request that became a job (API-3.5).
#[derive(Debug, Clone, Default)]
pub(in crate::query) struct Departure(Arc<AtomicU8>);

/// Nothing left.
const HELD: u8 = 0;
/// The first byte of the result may have left.
const LEFT: u8 = 1;
/// The request became a job.
const MOVED: u8 = 2;

impl Departure {
    /// The door is about to send the first byte of the result; whether it may.
    pub(in crate::query) fn leave(&self) -> bool {
        self.settle(LEFT) != MOVED
    }

    /// The request is about to become a job; whether it may.
    fn moves(&self) -> bool {
        self.settle(MOVED) != LEFT
    }

    /// Settles it as `state`, unless it was settled before; what it was.
    fn settle(&self, state: u8) -> u8 {
        let settled = self
            .0
            .compare_exchange(HELD, state, Ordering::AcqRel, Ordering::Acquire);
        settled.unwrap_or_else(|before| before)
    }
}

impl Jobs {
    /// The job that the request of `started` becomes because of `failure`, the timeout of its
    /// lane; `None` when the request goes on to end with it: it did not ask for it, its user may
    /// not, its answer began, or the job cannot be created (JOB-4.3a).
    pub(in crate::query) async fn moved(
        &self,
        started: &Admitted,
        failure: &Failure,
        departure: &Departure,
        progress: &mut Progress,
    ) -> Option<Moved> {
        if !may_move(started, failure) || !departure.moves() {
            return None;
        }
        if let Some(joined) = started.question.joined() {
            // The one that came first becomes the job of both.
            return joined.job().await;
        }
        // Its run writes the status from now on, so this is the last write of this request.
        progress.queued(1);
        progress.written().await;
        let request = started.question.asked()?;
        let new = NewJob {
            received: &started.received,
            identity: &started.identity,
            request,
            pinned: &started.pinned,
            work: JobWork::Query,
        };
        self.create(&new).await.ok().map(Box::new)
    }
}

/// Whether `failure` lets the request of `started` become a job (REC-8.4).
pub(in crate::query) fn may_move(started: &Admitted, failure: &Failure) -> bool {
    let timeout = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    matches!(failure, Failure::Execution(failure) if *failure == timeout)
        && started.received.takes_jobs
        && started.identity.scopes.contains(&Scope::Background)
        && started
            .question
            .asked()
            .is_some_and(|request| request.allow_background == Some(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_4_3a_either_the_answer_leaves_or_the_request_moves() {
        let leaves = Departure::default();
        assert!(leaves.leave());
        assert!(leaves.leave());
        assert!(!leaves.moves());
        let moves = Departure::default();
        assert!(moves.moves());
        assert!(!moves.leave());
    }
}
