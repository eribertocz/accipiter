//! What a request in the queue waits for: its turn, or the rejection of a circuit breaker that
//! opened. It is given at most once, from any thread.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

use accipiter_ports::{ExecutionTurn, LimitRejection};

/// What a request in the queue receives.
pub type Given = Result<ExecutionTurn, LimitRejection>;

/// The answer to one request, shared by the queue and the request.
#[derive(Clone, Default)]
pub struct Answer(Arc<Mutex<Slot>>);

#[derive(Default)]
struct Slot {
    given: Option<Given>,
    waker: Option<Waker>,
}

impl fmt::Debug for Answer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Answer")
    }
}

impl Answer {
    /// Gives `given` and wakes the request.
    pub fn give(&self, given: Given) {
        let waker = {
            let mut slot = self.slot();
            slot.given = Some(given);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// What was given, or a wait for it.
    pub fn poll(&self, context: &Context<'_>) -> Poll<Given> {
        let mut slot = self.slot();
        if let Some(given) = slot.given.take() {
            return Poll::Ready(given);
        }
        slot.waker = Some(context.waker().clone());
        Poll::Pending
    }

    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
