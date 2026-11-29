//! The real clock, which reads the system clock.
//!
//! This file is the only code of the workspace allowed to read the system time (ENG-4.2); the
//! `boundaries` check enforces it.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use super::{Clock, MonotonicInstant, UtcTimestamp};

/// The clock of the operating system.
///
/// Its monotonic origin is the moment it was created.
#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Creates a system clock whose monotonic origin is now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_utc(&self) -> UtcTimestamp {
        let unix_nanoseconds = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
            Err(before) => i128::try_from(before.duration().as_nanos())
                .map_or(i128::MIN, |nanoseconds| -nanoseconds),
        };
        UtcTimestamp::from_unix_nanoseconds(unix_nanoseconds)
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_origin(self.origin.elapsed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eng_4_2_system_clock_is_after_2026() {
        let first_of_november_2026 = 1_793_491_200_000_000_000;
        assert!(SystemClock::new().now_utc().unix_nanoseconds() > first_of_november_2026);
    }

    #[test]
    fn eng_4_2_system_monotonic_clock_never_goes_backwards() {
        let clock = SystemClock::new();
        let earlier = clock.now_monotonic();
        assert!(clock.now_monotonic() >= earlier);
    }
}
