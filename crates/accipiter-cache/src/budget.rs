//! The one counter of the bytes of everything that takes memory of the cache.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use accipiter_ports::ByteSize;

/// The bytes in use, never above the maximum.
#[derive(Debug)]
pub(crate) struct Budget {
    used: AtomicU64,
    maximum: ByteSize,
}

impl Budget {
    /// Nothing in use, at most `maximum`.
    pub(crate) const fn new(maximum: ByteSize) -> Self {
        Self {
            used: AtomicU64::new(0),
            maximum,
        }
    }

    /// The bytes in use.
    pub(crate) fn used(&self) -> u64 {
        self.used.load(Ordering::SeqCst)
    }

    /// The most bytes that can be in use.
    pub(crate) const fn maximum(&self) -> u64 {
        self.maximum.bytes()
    }

    /// Takes `bytes` until the reservation is dropped; `None` when they do not fit.
    pub(crate) fn reserve(self: &Arc<Self>, bytes: u64) -> Option<Reservation> {
        self.used
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |used| {
                used.checked_add(bytes)
                    .filter(|total| *total <= self.maximum())
            })
            .ok()?;
        Some(Reservation {
            budget: Arc::clone(self),
            bytes,
        })
    }
}

/// Bytes in use, given back when it is dropped.
#[derive(Debug)]
pub(crate) struct Reservation {
    budget: Arc<Budget>,
    bytes: u64,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.budget.used.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}
