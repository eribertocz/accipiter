//! When what is read again and again is due, by the injected clock (SES-6.1, CCH-7.4b).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_core::Clock;
use accipiter_ports::MonotonicInstant;

/// How often a background task asks whether its next reading is due. The interval of the readings
/// themselves is measured with the injected clock (ENG-4.2).
pub(super) const WAKE_INTERVAL: Duration = Duration::from_secs(1);

/// The readings of one thing, one every interval.
pub(super) struct Readings {
    interval: Duration,
    clock: Arc<dyn Clock>,
    last: Mutex<Option<MonotonicInstant>>,
}

impl Readings {
    /// Readings every `interval` of `clock`, of which none was made.
    pub(super) fn every(interval: Duration, clock: Arc<dyn Clock>) -> Self {
        Self {
            interval,
            clock,
            last: Mutex::new(None),
        }
    }

    /// Takes note that a reading begins now.
    pub(super) fn begin(&self) {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(self.clock.now_monotonic());
    }

    /// Whether a reading is due: the interval passed since the last one began, or none was made. It
    /// begins then.
    pub(super) fn begin_if_due(&self) -> bool {
        let now = self.clock.now_monotonic();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let due = last.is_none_or(|last| now.duration_since(last) >= self.interval);
        if due {
            *last = Some(now);
        }
        due
    }
}
