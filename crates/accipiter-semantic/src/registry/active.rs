//! The active model a replica serves, read again from the durable place at most every
//! 5 seconds, with the injected clock (ADM-3.5).

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::{ActiveModelState, Clock, MonotonicInstant};

/// How long a replica serves the active model it read before it reads the pointer again
/// (ADM-3.5) **[Default]**.
pub const REREAD_INTERVAL: Duration = Duration::from_secs(5);

/// The last active model this replica read, and when.
#[derive(Debug, Default)]
pub(crate) struct ActiveCache {
    last: Mutex<Option<(MonotonicInstant, ActiveModelState)>>,
}

impl ActiveCache {
    /// The state read less than [`REREAD_INTERVAL`] ago, if any.
    pub(crate) fn fresh(&self, clock: &dyn Clock) -> Option<ActiveModelState> {
        let now = clock.now_monotonic();
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.as_ref()
            .filter(|(read_at, _)| now.duration_since(*read_at) < REREAD_INTERVAL)
            .map(|(_, state)| state.clone())
    }

    /// Keeps `state`, read now.
    pub(crate) fn keep(&self, clock: &dyn Clock, state: ActiveModelState) {
        let now = clock.now_monotonic();
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some((now, state));
    }
}
