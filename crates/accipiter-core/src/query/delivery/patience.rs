//! What "in time" means for a client (LIM-7.1): how long an execution, with the worker process it
//! holds, waits for it before its batches go to the spool.

use std::time::Duration;

/// The bytes handed to a client, taken or on their way, for each millisecond more that an execution waits for it: 32 MiB in
/// about a second.
const BYTES_PER_MILLISECOND: u64 = 32 << 10;

/// The time one execution waits for its client.
#[derive(Debug)]
pub(super) struct Patience {
    /// How long it waits for a client to which nothing was handed yet.
    grace: Duration,
    waited: Duration,
}

impl Patience {
    /// The patience of an execution that waited nothing yet.
    pub(super) const fn new(grace: Duration) -> Self {
        Self {
            grace,
            waited: Duration::ZERO,
        }
    }

    /// How long the execution may still wait for a client to which `bytes` bytes were handed. In
    /// all, a client holds it the grace, and what those bytes need at [`BYTES_PER_MILLISECOND`].
    pub(super) fn left(&self, bytes: u64) -> Duration {
        let earned = Duration::from_millis(bytes / BYTES_PER_MILLISECOND);
        self.grace
            .saturating_add(earned)
            .saturating_sub(self.waited)
    }

    /// The execution waited `time` more.
    pub(super) const fn waited(&mut self, time: Duration) {
        self.waited = self.waited.saturating_add(time);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lim_7_1_the_time_an_execution_waits_for_its_client_is_bounded_in_all() {
        let grace = Duration::from_millis(250);
        let mut patience = Patience::new(grace);
        assert_eq!(patience.left(0), grace);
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
