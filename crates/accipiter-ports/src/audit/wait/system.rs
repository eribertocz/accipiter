//! The runtime implementation of the wait: one timer thread of the standard library, whose
//! deadlines come from the system clock through the clock interface (ENG-4.2).

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use super::AuditWait;
use crate::{Clock, MonotonicInstant, PortFuture, SystemClock};

/// The name of the timer thread.
const THREAD_NAME: &str = "accipiter-audit-wait";

/// Whether a wait is over, and who to wake when it is.
#[derive(Debug, Default)]
struct Alarm {
    rung: bool,
    waker: Option<Waker>,
}

type SharedAlarm = Arc<Mutex<Alarm>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the wait of `alarm` and wakes its task.
fn ring(alarm: &SharedAlarm) {
    let waker = {
        let mut alarm = lock(alarm);
        alarm.rung = true;
        alarm.waker.take()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
}

/// A wait that has not ended, ordered by its deadline, then by the order it was asked.
#[derive(Debug)]
struct Pending {
    deadline: MonotonicInstant,
    order: u64,
    alarm: SharedAlarm,
}

impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Pending {}

impl PartialOrd for Pending {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Pending {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.deadline, self.order).cmp(&(other.deadline, other.order))
    }
}

/// The waits not yet ended, and the state of the timer thread.
#[derive(Debug, Default)]
struct Timers {
    pending: BinaryHeap<Reverse<Pending>>,
    next_order: u64,
    running: bool,
    closed: bool,
}

/// What the timer thread shares with [`SystemWait`].
#[derive(Debug)]
struct Shared {
    clock: SystemClock,
    timers: Mutex<Timers>,
    changed: Condvar,
}

impl Shared {
    /// Ends every wait whose deadline has passed, or every wait once closed, and sleeps until
    /// the next deadline. Returns when [`SystemWait`] is dropped.
    fn run(&self) {
        let mut timers = lock(&self.timers);
        loop {
            let now = self.clock.now_monotonic();
            let closed = timers.closed;
            while let Some(Reverse(next)) = timers.pending.peek() {
                if !closed && next.deadline > now {
                    break;
                }
                if let Some(Reverse(ended)) = timers.pending.pop() {
                    ring(&ended.alarm);
                }
            }
            if closed {
                return;
            }
            timers = match timers.pending.peek() {
                None => self
                    .changed
                    .wait(timers)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(Reverse(next)) => {
                    let remaining = next.deadline.duration_since(now);
                    self.changed
                        .wait_timeout(timers, remaining)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }
}

/// The waits of a running Accipiter. Its timer thread starts with the first wait and ends when
/// it is dropped, ending every wait still pending.
///
/// If the operating system refuses the timer thread, every wait ends at once: a request then
/// stops waiting for its record instead of waiting without a limit (AUD-6.6).
#[derive(Debug)]
pub struct SystemWait {
    shared: Arc<Shared>,
}

impl SystemWait {
    /// The waits of a running Accipiter, with no timer thread yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                clock: SystemClock::new(),
                timers: Mutex::new(Timers::default()),
                changed: Condvar::new(),
            }),
        }
    }

    /// Hands `alarm` to the timer thread, or answers `false` when no thread can ring it.
    fn schedule(&self, duration: Duration, alarm: &SharedAlarm) -> bool {
        let now = self.shared.clock.now_monotonic().since_origin();
        let deadline = MonotonicInstant::from_origin(now.saturating_add(duration));
        let mut timers = lock(&self.shared.timers);
        if timers.closed {
            return false;
        }
        if !timers.running {
            let shared = Arc::clone(&self.shared);
            let started = thread::Builder::new()
                .name(THREAD_NAME.to_owned())
                .spawn(move || shared.run());
            if started.is_err() {
                return false;
            }
            timers.running = true;
        }
        let order = timers.next_order;
        timers.next_order = order.wrapping_add(1);
        timers.pending.push(Reverse(Pending {
            deadline,
            order,
            alarm: Arc::clone(alarm),
        }));
        drop(timers);
        self.shared.changed.notify_one();
        true
    }
}

impl Default for SystemWait {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SystemWait {
    fn drop(&mut self) {
        lock(&self.shared.timers).closed = true;
        self.shared.changed.notify_one();
    }
}

impl AuditWait for SystemWait {
    fn wait(&self, duration: Duration) -> PortFuture<'_, ()> {
        let alarm = SharedAlarm::default();
        if duration.is_zero() || !self.schedule(duration, &alarm) {
            ring(&alarm);
        }
        Box::pin(Rung(alarm))
    }
}

/// The future of one wait.
struct Rung(SharedAlarm);

impl Future for Rung {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let mut alarm = lock(&self.0);
        if alarm.rung {
            return Poll::Ready(());
        }
        alarm.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::task::Wake;

    use super::*;

    /// Wakes a channel, so that the test thread can block until a wait ends.
    struct Signal(Mutex<mpsc::Sender<()>>);

    impl Wake for Signal {
        fn wake(self: Arc<Self>) {
            let _ = lock(&self.0).send(());
        }
    }

    fn finish(mut future: PortFuture<'_, ()>) {
        let (sender, receiver) = mpsc::channel();
        let waker = Waker::from(Arc::new(Signal(Mutex::new(sender))));
        let mut context = Context::from_waker(&waker);
        while future.as_mut().poll(&mut context).is_pending() {
            receiver.recv().unwrap();
        }
    }

    #[test]
    fn aud_6_6_a_wait_ends_after_its_duration() {
        let wait = SystemWait::new();
        let clock = SystemClock::new();
        let before = clock.now_monotonic();
        finish(wait.wait(Duration::from_millis(20)));
        assert!(clock.now_monotonic().duration_since(before) >= Duration::from_millis(20));
    }

    #[test]
    fn aud_6_3_a_zero_wait_ends_at_once_and_waits_end_in_order() {
        let wait = SystemWait::new();
        let mut zero = wait.wait(Duration::ZERO);
        let mut context = Context::from_waker(Waker::noop());
        assert!(zero.as_mut().poll(&mut context).is_ready());
        let mut long = wait.wait(Duration::from_secs(3600));
        finish(wait.wait(Duration::from_millis(5)));
        assert!(long.as_mut().poll(&mut context).is_pending());
    }

    #[test]
    fn aud_6_6_dropping_the_waits_ends_every_pending_wait() {
        let wait = SystemWait::new();
        let pending = Arc::new(Mutex::new(Alarm::default()));
        assert!(wait.schedule(Duration::from_secs(3600), &pending));
        drop(wait);
        finish(Box::pin(Rung(pending)));
    }
}
