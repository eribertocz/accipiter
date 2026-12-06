//! The clock interface: the only way the workspace obtains the time (ENG-4.2).

mod instants;
mod rfc3339;
mod system;
mod test_clock;

pub use instants::{MonotonicInstant, UtcTimestamp};
pub use system::SystemClock;
pub use test_clock::TestClock;

/// A source of time.
///
/// Every crate that needs the time receives a `Clock`; none reads the system time itself
/// (ENG-4.2). With the same clock, the output is the same (ENG-4.1).
pub trait Clock: Send + Sync {
    /// Returns the current instant in UTC, as Unix time with nanoseconds, for timestamps.
    ///
    /// # Errors
    ///
    /// None: reading the clock cannot fail.
    fn now_utc(&self) -> UtcTimestamp;

    /// Returns the current monotonic instant, for measuring durations.
    ///
    /// Monotonic instants never go backwards, unlike UTC instants. They are comparable only
    /// with instants of the same clock.
    ///
    /// # Errors
    ///
    /// None: reading the clock cannot fail.
    fn now_monotonic(&self) -> MonotonicInstant;
}
