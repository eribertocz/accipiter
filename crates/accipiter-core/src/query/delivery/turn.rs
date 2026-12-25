//! The turn of a request in the worker processes of its lane: it asks for it, and waits for it in
//! the queue of the lane while its status says where it is (LIM-3.2, LIM-5, LIM-8.2, LIM-11.2).

use std::time::Duration;

use accipiter_ports::{AskedTurn, ExecutionTurn, LimitedUser, QueuedTurn};
use tokio::time::MissedTickBehavior;

use super::super::sharing::{Failure, Turn};
use super::super::timings::Stage;
use super::ending::timed;
use super::obtaining::{Obtaining, Stopped};

/// How often the position of a request that waits is looked at, for its status: every second
/// **[Default]**, as the progress of the data (API-6.1).
const POSITION_INTERVAL: Duration = Duration::from_secs(1);

/// The turn of a request.
pub(super) struct Granted {
    pub(super) turn: ExecutionTurn,
    /// Whether it waited in the queue.
    pub(super) waited: bool,
}

impl Obtaining<'_, '_> {
    /// Asks for the turn of the request, and waits for it if it has to. The next request of those
    /// that go on by themselves goes on as soon as this one asked: `alone` (REC-9.1b).
    ///
    /// # Errors
    ///
    /// A full queue, a wait that was too long, an open circuit breaker, or the withdrawal of the
    /// request.
    pub(super) async fn turn(&mut self, alone: Option<Turn>) -> Result<Granted, Stopped> {
        let started = self.started;
        // The wait in the queue belongs to stage 7 (LIM-3.2).
        let _stage = timed(self.run.components, started, Stage::Execute);
        let user = LimitedUser::of(&started.identity);
        let sources = started.plan.facts.data_sources(&started.versions);
        let asked = self.run.components.limits.ask_turn(&user, &sources);
        drop(alone);
        match asked.map_err(Failure::Limit)? {
            AskedTurn::Now(turn) => Ok(Granted {
                turn,
                waited: false,
            }),
            AskedTurn::Queued(queued) => Ok(Granted {
                turn: self.queued(queued).await?,
                waited: true,
            }),
        }
    }

    /// Waits in the queue, at most the maximum of its lane. A request that stops waiting leaves
    /// the queue (LIM-5.2, LIM-8.2). Its status is written meanwhile, and a store that does not
    /// answer holds back none of this.
    async fn queued(&mut self, mut queued: Box<dyn QueuedTurn>) -> Result<ExecutionTurn, Stopped> {
        let mut late = std::pin::pin!(tokio::time::sleep(queued.longest_wait()));
        let mut looks = tokio::time::interval(POSITION_INTERVAL);
        looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut writing = false;
        loop {
            tokio::select! {
                biased;
                () = self.run.withdrawal.withdrawn() => return Err(Stopped::Withdrawn),
                given = queued.turn() => return Ok(given.map_err(Failure::Limit)?),
                () = &mut late => return Err(Failure::Limit(queued.timed_out()).into()),
                () = self.progress.written(), if writing => writing = false,
                _ = looks.tick() => {
                    if let Some(position) = queued.position() {
                        self.progress.queued(position);
                        writing = true;
                    }
                }
            }
        }
    }
}
