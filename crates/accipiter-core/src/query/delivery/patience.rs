//! What "in time" means for a client (LIM-7.1): how long an execution, with the worker process it
//! holds, waits for it before its batches go to the spool.

use std::time::Duration;

/// How long an execution waits for a client that took nothing yet: more than a pause of a client
/// that keeps up, and little for a worker process.
const GRACE: Duration = Duration::from_millis(250);

/// The bytes a client takes for each millisecond more that an execution waits for it: 32 MiB in
/// about a second.
const BYTES_PER_MILLISECOND: u64 = 32 << 10;

/// The time one execution waited for its client.
#[derive(Debug, Default)]
pub(super) struct Patience(Duration);

impl Patience {
    /// How long the execution may still wait for a client that took `bytes` bytes. In all, a
    /// client holds it a quarter of a second, and what it needs for its result at
    /// [`BYTES_PER_MILLISECOND`].
    pub(super) fn left(&self, bytes: u64) -> Duration {
        let earned = Duration::from_millis(bytes / BYTES_PER_MILLISECOND);
        GRACE.saturating_add(earned).saturating_sub(self.0)
    }

    /// The execution waited `time` more.
    pub(super) const fn waited(&mut self, time: Duration) {
        self.0 = self.0.saturating_add(time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lim_7_1_the_time_an_execution_waits_for_its_client_is_bounded_in_all() {
        let mut patience = Patience::default();
        assert_eq!(patience.left(0), GRACE);
        patience.waited(Duration::from_millis(200));
        assert_eq!(patience.left(0), Duration::from_millis(50));
        assert_eq!(
            patience.left(1000 * BYTES_PER_MILLISECOND),
            Duration::from_millis(1050)
        );
        patience.waited(Duration::from_secs(3600));
        assert_eq!(patience.left(1 << 30), Duration::ZERO);
    }
}
