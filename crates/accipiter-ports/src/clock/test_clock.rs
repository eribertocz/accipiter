//! The test clock, which advances only when the test tells it to (CFS-3.11).

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::{Clock, MonotonicInstant, UtcTimestamp};

/// A clock for tests: it starts at a given instant and stands still until [`TestClock::advance`]
/// moves it.
///
/// Its monotonic origin is its start: the first monotonic instant it gives is zero.
#[derive(Debug)]
pub struct TestClock {
    elapsed: Mutex<Duration>,
    start: UtcTimestamp,
}

impl TestClock {
    /// Creates a test clock that stands at `start`.
    #[must_use]
    pub fn new(start: UtcTimestamp) -> Self {
        Self {
            elapsed: Mutex::new(Duration::ZERO),
            start,
        }
    }

    /// Moves the clock forward by `duration`, both its UTC and its monotonic instant.
    ///
    /// # Errors
    ///
    /// None. The elapsed time saturates at [`Duration::MAX`].
    pub fn advance(&self, duration: Duration) {
        let mut elapsed = self.elapsed.lock().unwrap_or_else(PoisonError::into_inner);
        *elapsed = elapsed.saturating_add(duration);
    }

    fn elapsed(&self) -> Duration {
        *self.elapsed.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTimestamp {
        let elapsed = i128::try_from(self.elapsed().as_nanos()).unwrap_or(i128::MAX);
        UtcTimestamp::from_unix_nanoseconds(self.start.unix_nanoseconds().saturating_add(elapsed))
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_origin(self.elapsed())
    }
}

#[cfg(test)]
mod tests {
    use super::super::SystemClock;
    use super::*;

    const START: UtcTimestamp = UtcTimestamp::from_unix_nanoseconds(1_800_000_000_123_456_789);

    #[test]
    fn eng_4_2_test_clock_stands_still_until_told() {
        let clock = TestClock::new(START);
        assert_eq!(clock.now_utc(), START);
        assert_eq!(clock.now_utc(), START);
        assert_eq!(
            clock.now_monotonic(),
            MonotonicInstant::from_origin(Duration::ZERO)
        );
        assert_eq!(clock.now_monotonic(), clock.now_monotonic());
    }

    #[test]
    fn eng_4_2_test_clock_advances_when_told() {
        let clock = TestClock::new(START);
        let earlier = clock.now_monotonic();
        clock.advance(Duration::from_nanos(1_500));
        clock.advance(Duration::from_secs(2));
        assert_eq!(
            clock.now_utc().unix_nanoseconds(),
            START.unix_nanoseconds() + 2_000_001_500
        );
        assert_eq!(
            clock.now_monotonic().duration_since(earlier),
            Duration::from_nanos(2_000_001_500)
        );
    }

    #[test]
    fn eng_4_1_two_test_clocks_told_alike_agree() {
        let first = TestClock::new(START);
        let second = TestClock::new(START);
        for clock in [&first, &second] {
            clock.advance(Duration::from_millis(250));
        }
        assert_eq!(first.now_utc(), second.now_utc());
        assert_eq!(first.now_monotonic(), second.now_monotonic());
    }

    #[test]
    fn eng_2_7_clock_interface_has_a_real_and_a_test_implementation() {
        let clocks: [Box<dyn Clock>; 2] = [
            Box::new(SystemClock::new()),
            Box::new(TestClock::new(START)),
        ];
        for clock in &clocks {
            let earlier = clock.now_monotonic();
            assert!(clock.now_monotonic() >= earlier);
        }
    }
}
