//! One of the simultaneous requests of a user, held until the last byte of its answer (LIM-4.3).

use std::fmt;

/// A slot among the simultaneous requests of a user in a lane, queued or executing (LIM-4.3).
///
/// The slot is freed when it is dropped, however the request ends. It is shared by the work of the
/// request and by its answer, and freed once both ended.
pub struct ConcurrencySlot {
    release: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl ConcurrencySlot {
    /// A slot that runs `release` once, when it is dropped.
    #[must_use]
    pub fn new(release: Box<dyn FnOnce() + Send + Sync>) -> Self {
        Self {
            release: Some(release),
        }
    }
}

impl Drop for ConcurrencySlot {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            release();
        }
    }
}

impl fmt::Debug for ConcurrencySlot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ConcurrencySlot")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn lim_4_3_a_slot_is_released_once_when_dropped() {
        let released = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&released);
        let slot = ConcurrencySlot::new(Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(released.load(Ordering::SeqCst), 0);
        drop(slot);
        assert_eq!(released.load(Ordering::SeqCst), 1);
    }
}
