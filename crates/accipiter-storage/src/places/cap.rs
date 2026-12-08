//! The size cap of each place (OPS-2.6).
//!
//! A place counts the bytes it holds: the sum of its objects when it is opened, then every
//! write it makes. A write first reserves its size; when the reservation would pass the cap the
//! write is refused before anything reaches the store. The count is per process: what another
//! replica writes is counted when the place is opened again.

use std::sync::{Mutex, PoisonError};

/// The share of the cap at which `storage_near_full` is raised: 80 % (OPS-2.6).
const NEAR_FULL_NUMERATOR: u128 = 4;
/// See [`NEAR_FULL_NUMERATOR`].
const NEAR_FULL_DENOMINATOR: u128 = 5;

/// The size cap of a place, in bytes: `max_bytes` (OPS-2.6). Never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaxBytes(u64);

impl MaxBytes {
    /// The cap `bytes`, or `None` for zero.
    #[must_use]
    pub const fn new(bytes: u64) -> Option<Self> {
        if bytes == 0 { None } else { Some(Self(bytes)) }
    }

    /// The cap in bytes.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.0
    }
}

/// How full a place is, as the caller reads it for the `storage_near_full` alarm (OPS-2.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill {
    /// The bytes the place holds.
    pub used_bytes: u64,
    /// The cap of the place.
    pub max_bytes: MaxBytes,
}

impl Fill {
    /// Whether the place holds at least 80 % of its cap: `storage_near_full` (OPS-2.6).
    #[must_use]
    pub fn is_near_full(self) -> bool {
        u128::from(self.used_bytes) * NEAR_FULL_DENOMINATOR
            >= u128::from(self.max_bytes.bytes()) * NEAR_FULL_NUMERATOR
    }
}

/// The count of a place against its cap.
#[derive(Debug)]
pub(super) struct Cap {
    max_bytes: MaxBytes,
    used_bytes: Mutex<u64>,
}

/// The cap would be passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Full;

impl Cap {
    pub(super) fn new(max_bytes: MaxBytes, used_bytes: u64) -> Self {
        Self {
            max_bytes,
            used_bytes: Mutex::new(used_bytes),
        }
    }

    pub(super) fn fill(&self) -> Fill {
        Fill {
            used_bytes: *self.lock(),
            max_bytes: self.max_bytes,
        }
    }

    /// Reserves `bytes` for a write that replaces an object of `replaced_bytes`, or [`Full`]
    /// when the place would then hold more than its cap.
    pub(super) fn reserve(&self, bytes: u64, replaced_bytes: u64) -> Result<Reservation<'_>, Full> {
        let mut used = self.lock();
        let after = used
            .saturating_sub(replaced_bytes)
            .checked_add(bytes)
            .ok_or(Full)?;
        if after > self.max_bytes.bytes() {
            return Err(Full);
        }
        *used = used.saturating_add(bytes);
        Ok(Reservation {
            cap: self,
            bytes,
            replaced_bytes,
            kept: false,
        })
    }

    /// Frees `bytes`, the size of a deleted object.
    pub(super) fn release(&self, bytes: u64) {
        let mut used = self.lock();
        *used = used.saturating_sub(bytes);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, u64> {
        self.used_bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Bytes reserved for one write. Dropped without [`Reservation::keep`], it gives them back.
#[derive(Debug)]
pub(super) struct Reservation<'cap> {
    cap: &'cap Cap,
    bytes: u64,
    replaced_bytes: u64,
    kept: bool,
}

impl Reservation<'_> {
    /// The write succeeded: the bytes of the replaced object are freed.
    pub(super) fn keep(mut self) {
        self.kept = true;
        let mut used = self.cap.lock();
        *used = used.saturating_sub(self.replaced_bytes);
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if !self.kept {
            let mut used = self.cap.lock();
            *used = used.saturating_sub(self.bytes);
        }
    }
}
