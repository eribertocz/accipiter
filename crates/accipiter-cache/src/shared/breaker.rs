//! When the shared tier is not asked (CCH-3.5a): after five failures in a row nothing is read nor
//! written during a pause; then one single read tries it, and the others go on without it until
//! that one is answered.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{Clock, MonotonicInstant};

/// The failures in a row that begin a pause.
const FAILURES: u32 = 5;

/// How long the tier is not asked, 30 seconds **[Default]**.
const PAUSE: Duration = Duration::from_secs(30);

/// The code of the event of a tier that is not asked, and of one that is asked again.
const CODE: &str = "ACC_CCH_SHARED_UNAVAILABLE";

#[derive(Debug, Clone, Copy)]
enum Mode {
    /// It is asked; the failures in a row.
    Asked(u32),
    /// It is not asked since this instant.
    Paused(MonotonicInstant),
    /// One read tries it.
    Tried,
}

#[derive(Debug)]
struct State {
    mode: Mode,
    /// Grows with each pause and each recovery: what was asked before says nothing afterwards.
    epoch: u64,
}

/// Whether the shared tier is asked.
pub(crate) struct Breaker {
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

impl Breaker {
    pub(crate) const fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::new(State {
                mode: Mode::Asked(0),
                epoch: 0,
            }),
        }
    }

    /// Admits one read; `None` while the tier is not asked.
    pub(crate) fn admit_read(self: &Arc<Self>) -> Option<Ticket> {
        let mut state = self.state();
        match state.mode {
            Mode::Asked(_) => Some(self.ticket(&state, Asks::Read)),
            Mode::Paused(since) if self.clock.now_monotonic().duration_since(since) >= PAUSE => {
                state.mode = Mode::Tried;
                Some(self.ticket(&state, Asks::Trial))
            }
            Mode::Paused(_) | Mode::Tried => None,
        }
    }

    /// Admits one write; `None` while the tier is not asked. A write never tries it.
    pub(crate) fn admit_write(self: &Arc<Self>) -> Option<Ticket> {
        let state = self.state();
        matches!(state.mode, Mode::Asked(_)).then(|| self.ticket(&state, Asks::Write))
    }

    /// Whether the tier is asked now.
    pub(crate) fn is_asked(&self) -> bool {
        matches!(self.state().mode, Mode::Asked(_))
    }

    fn ticket(self: &Arc<Self>, state: &State, asks: Asks) -> Ticket {
        Ticket {
            breaker: Arc::clone(self),
            epoch: state.epoch,
            asks,
            ended: false,
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes note that what `ticket` asked was `answered`.
    fn end(&self, ticket: &Ticket, answered: bool) {
        let event = {
            let mut state = self.state();
            if state.epoch != ticket.epoch {
                return;
            }
            state.end(ticket.asks, answered, self.clock.now_monotonic())
        };
        match event {
            Some(Event::Unavailable) => tracing::warn!(code = CODE, outcome = "unavailable"),
            Some(Event::Recovered) => tracing::info!(code = CODE, outcome = "recovered"),
            None => {}
        }
    }
}

/// What happened to the tier, to be recorded once.
enum Event {
    Unavailable,
    Recovered,
}

impl State {
    fn end(&mut self, asks: Asks, answered: bool, now: MonotonicInstant) -> Option<Event> {
        match (self.mode, asks) {
            (Mode::Tried, Asks::Trial) if answered => {
                self.change(Mode::Asked(0));
                Some(Event::Recovered)
            }
            (Mode::Tried, Asks::Trial) => {
                self.change(Mode::Paused(now));
                None
            }
            // A write that is answered does not hide that the reads are not: they are what makes
            // a request wait.
            (Mode::Asked(_), Asks::Write) if answered => None,
            (Mode::Asked(_), _) if answered => {
                self.mode = Mode::Asked(0);
                None
            }
            (Mode::Asked(failures), _) if failures + 1 < FAILURES => {
                self.mode = Mode::Asked(failures + 1);
                None
            }
            (Mode::Asked(_), _) => {
                self.change(Mode::Paused(now));
                Some(Event::Unavailable)
            }
            (Mode::Paused(_) | Mode::Tried, _) => None,
        }
    }

    const fn change(&mut self, mode: Mode) {
        self.mode = mode;
        self.epoch += 1;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asks {
    Read,
    Write,
    /// The read that tries the tier after a pause.
    Trial,
}

/// Something asked to the tier. A trial that is dropped without an end did not try it: the pause
/// begins again.
pub(crate) struct Ticket {
    breaker: Arc<Breaker>,
    epoch: u64,
    asks: Asks,
    ended: bool,
}

impl Ticket {
    /// Whether it is the read that tries the tier: no other request waits for it.
    pub(crate) fn is_trial(&self) -> bool {
        self.asks == Asks::Trial
    }

    /// The tier answered in time.
    pub(crate) fn answered(mut self) {
        self.ended = true;
        self.breaker.end(&self, true);
    }

    /// The tier failed, or did not answer in time.
    pub(crate) fn failed(mut self) {
        self.ended = true;
        self.breaker.end(&self, false);
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if !self.ended && self.is_trial() {
            self.breaker.end(self, false);
        }
    }
}
