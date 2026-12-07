//! Whether the replica can serve requests, as `/readyz` reports it (API-9.2).
//!
//! The dependencies are asked by a background check, every 5 seconds **[Default]** of the
//! injected clock; `/readyz` answers from the last check and never calls a dependency itself.
//! Before the first check the replica is not ready. The active model and the publication are
//! not dependencies (API-9.2a).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::MonotonicInstant;
use tokio::task::JoinHandle;

use super::QueryPath;

/// How often the dependencies are checked: every 5 seconds **[Default]** (API-9.2).
pub const READINESS_INTERVAL: Duration = Duration::from_secs(5);

/// How often the background task looks whether a check is due.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// The result of the last check, and when it was made.
#[derive(Debug, Default)]
pub(super) struct Readiness {
    ready: AtomicBool,
    last_check: Mutex<Option<MonotonicInstant>>,
}

impl Readiness {
    /// Whether a check is due at `now`, which then counts as the instant of the new check.
    fn due(&self, now: MonotonicInstant) -> bool {
        let mut last = self
            .last_check
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let due = last.is_none_or(|checked| now.duration_since(checked) >= READINESS_INTERVAL);
        if due {
            *last = Some(now);
        }
        due
    }
}

impl QueryPath {
    /// Whether the replica can serve requests, from the last background check (API-9.2). It
    /// calls no dependency.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.readiness.ready.load(Ordering::Acquire)
    }

    /// The background check: when no check was made yet, or 5 seconds passed since the last
    /// one by the injected clock, asks every dependency and keeps whether all are available
    /// (API-9.2). Otherwise it does nothing.
    pub async fn check_readiness(&self) {
        if !self.readiness.due(self.components.clock.now_monotonic()) {
            return;
        }
        let mut ready = true;
        for probe in &self.components.readiness {
            ready &= probe.is_available().await;
        }
        self.readiness.ready.store(ready, Ordering::Release);
    }

    /// Runs [`QueryPath::check_readiness`] in the background until the returned watch is
    /// dropped.
    #[must_use]
    pub fn watch_readiness(self: &Arc<Self>) -> ReadinessWatch {
        let path = Arc::clone(self);
        ReadinessWatch(tokio::spawn(async move {
            loop {
                path.check_readiness().await;
                tokio::time::sleep(POLL_INTERVAL).await;
            }
        }))
    }
}

/// The background check of readiness, which stops when it is dropped.
#[derive(Debug)]
pub struct ReadinessWatch(JoinHandle<()>);

impl Drop for ReadinessWatch {
    fn drop(&mut self) {
        self.0.abort();
    }
}
