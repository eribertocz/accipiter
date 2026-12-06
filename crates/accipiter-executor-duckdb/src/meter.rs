//! What the main process counts while a query runs: its rows, its time and its cancellation
//! (EXD-6.1 to EXD-6.3, LIM-6.1). The time is read only from the injected clock (ENG-4.2).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use accipiter_ports::{Clock, ExecutionLimits, MonotonicInstant};

use crate::failure::ExecutionError;

/// How often a waiting main process looks at the clock and the cancellation.
pub const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// A request to cancel one execution, shared with whoever may cancel it (EXD-6.3).
#[derive(Debug, Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    /// Asks the execution to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether the execution was asked to stop.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The count of one execution against its limits.
pub struct Meter<'a> {
    clock: &'a dyn Clock,
    started: MonotonicInstant,
    timeout: Duration,
    max_rows: u64,
    rows: u64,
    cancellation: &'a Cancellation,
}

impl<'a> Meter<'a> {
    /// A count that starts now, by `clock`, against `limits`.
    #[must_use]
    pub fn start(
        clock: &'a dyn Clock,
        limits: &ExecutionLimits,
        cancellation: &'a Cancellation,
    ) -> Self {
        Self {
            clock,
            started: clock.now_monotonic(),
            timeout: limits.timeout(),
            max_rows: limits.max_rows(),
            rows: 0,
            cancellation,
        }
    }

    /// Counts `rows` more rows, then checks the time and the cancellation.
    ///
    /// # Errors
    ///
    /// [`ExecutionError::RowsExceeded`] once the rows are over the maximum (EXD-6.1), and the
    /// errors of [`Meter::check`].
    pub fn count(&mut self, rows: usize) -> Result<(), ExecutionError> {
        self.rows = self
            .rows
            .saturating_add(u64::try_from(rows).unwrap_or(u64::MAX));
        if self.rows > self.max_rows {
            return Err(ExecutionError::RowsExceeded);
        }
        self.check()
    }

    /// Checks the time and the cancellation.
    ///
    /// # Errors
    ///
    /// [`ExecutionError::Cancelled`] once cancelled (EXD-6.3), and
    /// [`ExecutionError::TimeExceeded`] once the time since the start is over the limit
    /// (EXD-6.2).
    pub fn check(&self) -> Result<(), ExecutionError> {
        if self.cancellation.is_cancelled() {
            return Err(ExecutionError::Cancelled);
        }
        if self.clock.now_monotonic().duration_since(self.started) > self.timeout {
            return Err(ExecutionError::TimeExceeded);
        }
        Ok(())
    }

    /// The clock of the count.
    #[must_use]
    pub fn clock(&self) -> &'a dyn Clock {
        self.clock
    }
}

#[cfg(test)]
mod tests {
    use accipiter_ports::{ByteSize, TestClock, UtcTimestamp};

    use super::*;

    fn limits(max_rows: u64) -> ExecutionLimits {
        ExecutionLimits::new(
            Duration::from_secs(30),
            max_rows,
            ByteSize::new(1 << 20),
            ByteSize::new(1 << 30),
            ByteSize::new(1 << 30),
        )
    }

    fn clock() -> TestClock {
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(0))
    }

    #[test]
    fn exd_6_1_rows_over_the_maximum_are_rexe_01() {
        let clock = clock();
        let cancellation = Cancellation::default();
        let mut meter = Meter::start(&clock, &limits(10), &cancellation);
        assert_eq!(meter.count(10), Ok(()));
        assert_eq!(meter.count(1), Err(ExecutionError::RowsExceeded));
    }

    #[test]
    fn exd_6_2_time_over_the_limit_is_rexe_02() {
        let clock = clock();
        let cancellation = Cancellation::default();
        let meter = Meter::start(&clock, &limits(10), &cancellation);
        clock.advance(Duration::from_secs(30));
        assert_eq!(meter.check(), Ok(()));
        clock.advance(Duration::from_millis(1));
        assert_eq!(meter.check(), Err(ExecutionError::TimeExceeded));
    }

    #[test]
    fn exd_6_3_a_cancelled_execution_stops() {
        let clock = clock();
        let cancellation = Cancellation::default();
        let meter = Meter::start(&clock, &limits(10), &cancellation);
        cancellation.clone().cancel();
        assert_eq!(meter.check(), Err(ExecutionError::Cancelled));
    }
}
