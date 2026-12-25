//! One execution in progress: who takes part in it, who waits for it and in which order.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{CacheMark, CachedResult, Cancellation, ManifestId};
use tokio::sync::{oneshot, watch};

use super::{ExecutionKey, Failure, Sharing};

/// An execution in progress.
pub(super) struct Running {
    /// The mark of the cache when it began (REC-9.1a).
    pub(super) began: CacheMark,
    /// Its cancellation, asked once no request is left (REC-9.3).
    pub(super) cancellation: Cancellation,
    /// The requests that take part, changed only under the lock of the executions.
    participants: AtomicUsize,
    /// The requests that wait, in the order in which they came.
    waiting: Mutex<VecDeque<Request>>,
    /// Whether the execution stopped.
    stopped: watch::Sender<bool>,
}

/// A request that waits.
struct Request {
    /// The publication it pinned, which may be another than the one the execution reads.
    publication: ManifestId,
    waited: oneshot::Sender<Waited>,
}

/// What a request that waited receives.
pub(in crate::query) enum Waited {
    /// The complete result.
    Complete(Arc<CachedResult>),
    /// The failure of the execution (REC-9.4).
    Failed(Failure),
    /// The result cannot be shared: the request goes on by itself now that its turn came
    /// (REC-9.1b).
    Alone(Turn),
}

/// The wait of one request.
pub(in crate::query) struct Waiting(oneshot::Receiver<Waited>);

impl Waiting {
    /// What the request receives, once the execution ended or can no longer be shared.
    pub(in crate::query) async fn ended(self) -> Waited {
        let ended = self.0.await;
        ended.unwrap_or(Waited::Failed(Failure::Unexpected))
    }
}

/// The turn of a request to go on by itself. Once it is dropped, because the request asked for a
/// worker process or went away, the next one in the order of arrival has it.
pub(in crate::query) struct Turn(Arc<Running>);

impl Drop for Turn {
    fn drop(&mut self) {
        Running::next_turn(&self.0);
    }
}

impl Running {
    /// An execution that begins at `began`.
    pub(super) fn began_at(began: CacheMark) -> Self {
        Self {
            began,
            cancellation: Cancellation::default(),
            participants: AtomicUsize::new(0),
            waiting: Mutex::default(),
            stopped: watch::Sender::new(false),
        }
    }

    /// One more request, which pinned `publication`, waits after those that already do.
    pub(super) fn wait(&self, publication: ManifestId) -> Waiting {
        let (waited, receiver) = oneshot::channel();
        self.queue().push_back(Request {
            publication,
            waited,
        });
        Waiting(receiver)
    }

    /// Tells every request that waits what `ended` gives.
    pub(super) fn tell(&self, ended: impl Fn() -> Waited) {
        let waiting = std::mem::take(&mut *self.queue());
        send(waiting, ended);
    }

    /// Tells what `ended` gives to the requests that wait and pinned `publication`; the others
    /// keep their order.
    pub(super) fn tell_readers(&self, publication: &ManifestId, ended: impl Fn() -> Waited) {
        let readers = {
            let mut queue = self.queue();
            let waiting = std::mem::take(&mut *queue);
            let (readers, others) = waiting
                .into_iter()
                .partition(|request| request.publication == *publication);
            *queue = others;
            readers
        };
        send(readers, ended);
    }

    /// Gives the turn to the first request that waits, if any (REC-9.1b).
    pub(super) fn next_turn(running: &Arc<Self>) {
        let next = {
            let mut queue = running.queue();
            std::iter::from_fn(|| queue.pop_front()).find(|request| !request.waited.is_closed())
        };
        if let Some(next) = next {
            // One that goes away right now drops its turn, which passes to the one after it.
            let _ = next.waited.send(Waited::Alone(Turn(Arc::clone(running))));
        }
    }

    /// Marks that the execution stopped.
    pub(super) fn stop(&self) {
        self.stopped.send_replace(true);
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, VecDeque<Request>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Sends what `ended` gives to each of `requests`.
fn send(requests: VecDeque<Request>, ended: impl Fn() -> Waited) {
    for request in requests {
        // A request that went away does not listen.
        let _ = request.waited.send(ended());
    }
}

/// The part of one request in an execution, until it is dropped. The last one to leave cancels the
/// execution, which nobody can join any more (REC-9.3).
pub(in crate::query) struct Participation {
    sharing: Arc<Sharing>,
    pub(super) key: Option<ExecutionKey>,
    pub(super) running: Arc<Running>,
}

impl Participation {
    /// One more request takes part in `running`, registered as `key`: called with the executions
    /// locked, or before anybody else knows `running`.
    pub(super) fn new(
        sharing: &Arc<Sharing>,
        key: Option<ExecutionKey>,
        running: Arc<Running>,
    ) -> Self {
        running.participants.fetch_add(1, Ordering::SeqCst);
        Self {
            sharing: Arc::clone(sharing),
            key,
            running,
        }
    }

    /// Withdraws the request (REC-9.3); the last one waits until the execution stopped.
    pub(in crate::query) async fn withdraw(self) {
        let running = Arc::clone(&self.running);
        drop(self);
        if running.participants.load(Ordering::SeqCst) == 0 {
            let _ = running
                .stopped
                .subscribe()
                .wait_for(|stopped| *stopped)
                .await;
        }
    }
}

impl Drop for Participation {
    fn drop(&mut self) {
        let mut executions = self.sharing.executions();
        if self.running.participants.fetch_sub(1, Ordering::SeqCst) == 1 {
            if let Some(key) = &self.key {
                super::RemoveRunning::remove_running(&mut *executions, key, &self.running);
            }
            self.running.cancellation.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    fn publication() -> ManifestId {
        ManifestId::new(&"a".repeat(32)).unwrap()
    }

    /// What `waiting` received, if anything.
    fn received(waiting: Waiting) -> Option<Waited> {
        let mut context = Context::from_waker(Waker::noop());
        match pin!(waiting.ended()).as_mut().poll(&mut context) {
            Poll::Ready(waited) => Some(waited),
            Poll::Pending => None,
        }
    }

    #[test]
    fn rec_9_1b_the_turns_pass_in_the_order_of_arrival_and_over_who_left() {
        let running = Arc::new(Running::began_at(CacheMark::default()));
        let [first, second, third, fourth] = [(); 4].map(|()| running.wait(publication()));
        drop(second);
        Running::next_turn(&running);
        let Some(Waited::Alone(turn)) = received(first) else {
            panic!("the first has its turn");
        };
        assert_eq!(running.queue().len(), 3, "one turn at a time");
        drop(turn);
        assert_eq!(running.queue().len(), 1, "the second had left");
        assert!(matches!(received(third), Some(Waited::Alone(_))));
        assert!(matches!(received(fourth), Some(Waited::Alone(_))));
    }

    #[test]
    fn rec_9_1b_the_turn_passes_over_any_number_of_requests_that_left() {
        let running = Arc::new(Running::began_at(CacheMark::default()));
        for _ in 0..200_000 {
            drop(running.wait(publication()));
        }
        let last = running.wait(publication());
        Running::next_turn(&running);
        assert!(matches!(received(last), Some(Waited::Alone(_))));
    }
}
