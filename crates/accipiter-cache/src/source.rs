//! What a replica reads again and again, whose failure is told once.

use std::sync::atomic::{AtomicBool, Ordering};

/// One of the things a replica reads, whose failure is logged once, not at each read.
pub(crate) struct Source {
    reason: &'static str,
    failing: AtomicBool,
}

impl Source {
    pub(crate) const fn new(reason: &'static str) -> Self {
        Self {
            reason,
            failing: AtomicBool::new(false),
        }
    }

    /// Tells how the read `read` ended, if the one before it ended otherwise.
    pub(crate) fn ended<T, E>(&self, read: &Result<T, E>) {
        let failed = read.is_err();
        if self.failing.swap(failed, Ordering::Relaxed) != failed {
            let outcome = if failed { "unavailable" } else { "recovered" };
            tracing::warn!(source = "cache", outcome, reason = self.reason);
        }
    }
}
