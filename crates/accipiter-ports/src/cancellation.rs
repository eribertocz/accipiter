//! The cancellation of one execution, shared between the request path and the executor
//! (EXD-6.3, REC-12.1).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rec_12_1_a_cancellation_is_seen_by_every_clone() {
        let cancellation = Cancellation::default();
        let seen = cancellation.clone();
        assert!(!seen.is_cancelled());
        cancellation.cancel();
        assert!(seen.is_cancelled());
    }
}
