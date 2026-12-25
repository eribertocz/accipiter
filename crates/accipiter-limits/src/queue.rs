//! The turns of the worker processes: who runs next in each lane, over the queue of the lane, the
//! maximum of each source and its circuit breaker (LIM-5, LIM-9).
//!
//! It is the one place that decides who runs next, and it knows no engine: whoever holds an
//! [`ExecutionTurn`] runs a query, and its end gives back the process and the places it took. A
//! lock is held only to decide, never while a query runs or a process starts.
//!
//! After each decision, nobody who waits could run: the decision that frees a process or a place
//! gives every turn it makes possible. A request that asks for its turn and can run is therefore
//! first (LIM-5.1).

mod answer;
mod circuit;
mod ring;
mod state;

use std::collections::BTreeSet;
use std::fmt;
use std::future::poll_fn;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{
    AskedTurn, CircuitStatus, Clock, ExecutionTurn, Lane, LimitRejection, LimitedUser,
    LimitsMonitor, PortFuture, QueuedTurn, SourceAnswer,
};

use crate::{LaneSettings, LimitsSettings};
use answer::{Answer, Given};
use ring::{Place, Sources};
use state::{State, Waiter};

/// The turns of every lane of a replica.
#[derive(Clone)]
pub struct Turns(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    clock: Arc<dyn Clock>,
    monitor: Arc<dyn LimitsMonitor>,
}

/// A query that took its turn: its number, the index of its lane and the sources it reads.
#[derive(Clone, Debug)]
struct Taken {
    number: u64,
    lane: usize,
    sources: Sources,
}

/// What a decision gives to requests that waited, once the lock is free.
type Gifts = Vec<(Answer, Result<Taken, LimitRejection>)>;

/// The occupancy of one lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Occupancy {
    /// The worker processes that run a query.
    pub busy: u64,
    /// The requests that wait.
    pub queued: u64,
}

impl Turns {
    /// The turns of the lanes and the sources of `settings`, timed by `clock` (ENG-4.2) and
    /// reported to `monitor`.
    pub fn new(
        settings: &LimitsSettings,
        clock: Arc<dyn Clock>,
        monitor: Arc<dyn LimitsMonitor>,
    ) -> Self {
        for (lane, _) in &settings.lanes {
            monitor.occupancy(lane, 0, 0);
        }
        for source in settings.sources.keys() {
            monitor.declared(source);
        }
        Self(Arc::new(Shared {
            state: Mutex::new(State::new(settings)),
            clock,
            monitor,
        }))
    }

    /// Asks for the turn of a query of `user` in its lane, which reads `sources`.
    ///
    /// # Errors
    ///
    /// As [`accipiter_ports::RequestLimits::ask_turn`]. A lane without worker processes serves no
    /// query: its queue is always full.
    pub fn ask(
        &self,
        user: &LimitedUser,
        sources: &BTreeSet<String>,
    ) -> Result<AskedTurn, LimitRejection> {
        let shared = &self.0;
        let now = shared.clock.now_monotonic();
        let sources: Sources = Arc::new(sources.clone());
        let mut state = shared.state();
        let Some((lane, settings)) = state.find(user.lane()) else {
            return Err(LimitRejection::QueueFull {
                retry_after_seconds: 1,
            });
        };
        state.let_in(&sources, now)?;
        if state.can_run(lane, &sources) {
            let number = state.admit(&sources);
            let taken = state.take(number, lane, &sources);
            shared.report_waited(&state, lane, Duration::ZERO);
            shared.report(&state, lane);
            drop(state);
            return Ok(AskedTurn::Now(shared.turn(taken)));
        }
        let full = LimitRejection::QueueFull {
            retry_after_seconds: settings.retry_after_seconds(),
        };
        if state.occupancy(lane).queued >= settings.queue_length.get() {
            return Err(full);
        }
        let answer = Answer::default();
        let waiter = Waiter {
            number: state.admit(&sources),
            answer: answer.clone(),
            since: now,
        };
        let place = state.queue(lane, user, &sources, waiter).ok_or(full)?;
        shared.report(&state, lane);
        drop(state);
        Ok(AskedTurn::Queued(Box::new(Queued {
            shared: Arc::clone(shared),
            lane,
            settings,
            place,
            answer,
        })))
    }

    /// The occupancy of `lane`, with its settings, if it has worker processes.
    pub fn occupancy(&self, lane: &Lane) -> Option<(LaneSettings, Occupancy)> {
        let state = self.0.state();
        let (index, settings) = state.find(lane)?;
        Some((settings, state.occupancy(index)))
    }

    /// The circuit breaker of each source, by name (LIM-11.4a).
    pub fn circuits(&self) -> Vec<CircuitStatus> {
        let now = self.0.clock.now_monotonic();
        self.0.state().circuits(now)
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The turn of the query `taken`, which gives back what it took at its end.
    fn turn(self: &Arc<Self>, taken: Taken) -> ExecutionTurn {
        let shared = Arc::clone(self);
        ExecutionTurn::new(Box::new(move |answer| shared.ended(&taken, &answer)))
    }

    /// The query `taken` ended and told `answer` of its sources: what it took is given to whoever
    /// waits for it (LIM-5.3, LIM-9.1), and the circuit breakers learn of it (LIM-9.2, LIM-9.3).
    fn ended(self: &Arc<Self>, taken: &Taken, answer: &SourceAnswer) {
        let now = self.clock.now_monotonic();
        let mut state = self.state();
        state.give_back(taken);
        let (changes, mut gifts) = state.told(taken, answer, now);
        gifts.extend(state.serve_waiting().into_iter().map(|(waiter, taken)| {
            let wait = now.duration_since(waiter.since);
            self.report_waited(&state, taken.lane, wait);
            (waiter.answer, Ok(taken))
        }));
        for change in &changes {
            self.monitor.circuit(change);
        }
        for lane in 0..state.lanes() {
            self.report(&state, lane);
        }
        drop(state);
        self.give(gifts);
    }

    /// Gives each of `gifts` to the request that waits for it. A request that went away gives its
    /// turn back.
    fn give(self: &Arc<Self>, gifts: Gifts) {
        for (answer, given) in gifts {
            answer.give(given.map(|taken| self.turn(taken)));
        }
    }

    /// Withdraws the request at `place` of the queue of `lane`, if it still waits (LIM-5.2,
    /// LIM-8.2).
    fn withdraw(&self, lane: usize, place: &Place) {
        let now = self.clock.now_monotonic();
        let mut state = self.state();
        if let Some(waiter) = state.withdraw(lane, place) {
            self.report_waited(&state, lane, now.duration_since(waiter.since));
            self.report(&state, lane);
        }
    }

    fn report(&self, state: &State, lane: usize) {
        if let Some(name) = state.name(lane) {
            let Occupancy { busy, queued } = state.occupancy(lane);
            self.monitor.occupancy(name, busy, queued);
        }
    }

    fn report_waited(&self, state: &State, lane: usize, wait: Duration) {
        if let Some(name) = state.name(lane) {
            self.monitor.waited(name, wait);
        }
    }
}

/// A request in the queue of its lane, which leaves it once dropped.
struct Queued {
    shared: Arc<Shared>,
    lane: usize,
    settings: LaneSettings,
    place: Place,
    answer: Answer,
}

impl fmt::Debug for Queued {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Queued")
    }
}

impl QueuedTurn for Queued {
    fn turn(&mut self) -> PortFuture<'_, Given> {
        Box::pin(poll_fn(|context| self.answer.poll(context)))
    }

    fn position(&self) -> Option<u64> {
        self.shared.state().position(self.lane, &self.place)
    }

    fn longest_wait(&self) -> Duration {
        self.settings.queue_wait
    }

    fn timed_out(&self) -> LimitRejection {
        LimitRejection::QueueTimeout {
            retry_after_seconds: self.settings.retry_after_seconds(),
        }
    }
}

impl Drop for Queued {
    fn drop(&mut self) {
        self.shared.withdraw(self.lane, &self.place);
    }
}

#[cfg(test)]
mod tests;
