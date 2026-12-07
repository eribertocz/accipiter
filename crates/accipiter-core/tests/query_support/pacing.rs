//! The time the test implementations take, and the dependencies of readiness (AUD-3.1,
//! API-9.2).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use accipiter_core::TestClock;
use accipiter_ports::{PortFuture, ReadinessProbe};

/// The time a test implementation takes, by the test clock: it moves the clock forward by
/// `duration` each time the implementation is called, so that the stage that calls it lasts that
/// long (AUD-3.1).
#[derive(Default)]
pub struct Pace {
    clock: OnceLock<Arc<TestClock>>,
    duration: Mutex<Duration>,
}

impl Pace {
    /// Moves `clock` on each call.
    pub fn attach(&self, clock: Arc<TestClock>) {
        let _ = self.clock.set(clock);
    }

    /// Each call takes `duration`.
    pub fn set(&self, duration: Duration) {
        *self.duration.lock().unwrap() = duration;
    }

    /// One call: the clock moves by the duration.
    pub fn pass(&self) {
        if let Some(clock) = self.clock.get() {
            clock.advance(*self.duration.lock().unwrap());
        }
    }
}

/// A dependency of readiness that counts the times it is asked; a test can make it unavailable.
pub struct TestProbe {
    pub available: AtomicBool,
    pub asked: AtomicUsize,
}

impl Default for TestProbe {
    fn default() -> Self {
        Self {
            available: AtomicBool::new(true),
            asked: AtomicUsize::new(0),
        }
    }
}

impl ReadinessProbe for TestProbe {
    fn is_available(&self) -> PortFuture<'_, bool> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let available = self.available.load(Ordering::SeqCst);
        Box::pin(async move { available })
    }
}
