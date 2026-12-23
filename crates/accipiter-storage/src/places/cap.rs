//! The size cap of each place (OPS-2.6).
//!
//! A place counts the bytes it holds: the sum of its objects when it is opened, then every
//! write it makes. A write first reserves its size; when the reservation would pass the cap the
//! write is refused before anything reaches the store. The count is per process: what another
//! replica writes or deletes is counted when the place is opened again, or when the whole place is
//! listed again ([`Cap::recount`]), as the replicas do with the work place (CCH-5.4b).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use accipiter_ports::StoreRoom;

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
    count: Arc<Mutex<Count>>,
}

/// What a place counts.
#[derive(Debug, Default)]
struct Count {
    /// The bytes of its objects.
    stored: u64,
    /// The bytes of the writes in progress.
    reserved: u64,
    /// The bytes written since the listing in progress began, if there is one.
    since_listing: Option<u64>,
}

impl Count {
    const fn used(&self) -> u64 {
        self.stored.saturating_add(self.reserved)
    }
}

/// The cap would be passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Full;

impl Cap {
    pub(super) fn new(max_bytes: MaxBytes, used_bytes: u64) -> Self {
        Self {
            max_bytes,
            count: Arc::new(Mutex::new(Count {
                stored: used_bytes,
                ..Count::default()
            })),
        }
    }

    pub(super) fn fill(&self) -> Fill {
        Fill {
            used_bytes: self.lock().used(),
            max_bytes: self.max_bytes,
        }
    }

    /// Reserves `bytes` for a write that replaces an object of `replaced_bytes`, or [`Full`]
    /// when the place would then hold more than its cap. An empty object is never refused:
    /// a place above its cap, which other replicas filled, can still be claimed by the pass that
    /// lowers it (CCH-5.4).
    pub(super) fn reserve(&self, bytes: u64, replaced_bytes: u64) -> Result<Reservation, Full> {
        let mut count = self.lock();
        let after = count
            .used()
            .saturating_sub(replaced_bytes)
            .checked_add(bytes)
            .ok_or(Full)?;
        if bytes > 0 && after > self.max_bytes.bytes() {
            return Err(Full);
        }
        Ok(self.reserved(&mut count, bytes, replaced_bytes))
    }

    /// Reserves `bytes` for a new entry of the cache, or `None` when the place would then hold
    /// more than 80 % of its cap: it never takes the room of the others (CCH-5.4b).
    pub(super) fn reserve_entry(&self, bytes: u64) -> Option<Reservation> {
        let mut count = self.lock();
        let after = count.used().checked_add(bytes)?;
        let within = u128::from(after) * NEAR_FULL_DENOMINATOR
            <= u128::from(self.max_bytes.bytes()) * NEAR_FULL_NUMERATOR;
        within.then(|| self.reserved(&mut count, bytes, 0))
    }

    fn reserved(&self, count: &mut Count, bytes: u64, replaced_bytes: u64) -> Reservation {
        count.reserved = count.reserved.saturating_add(bytes);
        Reservation {
            count: Arc::clone(&self.count),
            bytes,
            replaced_bytes,
            kept: false,
        }
    }

    /// Frees `bytes`, the size of a deleted object.
    pub(super) fn release(&self, bytes: u64) {
        let mut count = self.lock();
        count.stored = count.stored.saturating_sub(bytes);
    }

    /// Begins to count again from a listing of the whole place. Dropping what it gives leaves the
    /// count as it was.
    pub(super) fn recount(&self) -> Recount<'_> {
        self.lock().since_listing = Some(0);
        Recount { cap: self }
    }

    fn lock(&self) -> MutexGuard<'_, Count> {
        lock(&self.count)
    }
}

fn lock(count: &Mutex<Count>) -> MutexGuard<'_, Count> {
    count.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A listing of the whole place in progress.
#[derive(Debug)]
pub(super) struct Recount<'cap> {
    cap: &'cap Cap,
}

impl Recount<'_> {
    /// The listing ended and found `listed` bytes: they are the count, with what was written
    /// meanwhile, which the listing may have missed. What it did find is counted twice until the
    /// next listing, so the place never holds more than it counts because of it.
    pub(super) fn ended(self, listed: u64) {
        let mut count = self.cap.lock();
        count.stored = listed.saturating_add(count.since_listing.unwrap_or(0));
    }
}

impl Drop for Recount<'_> {
    fn drop(&mut self) {
        self.cap.lock().since_listing = None;
    }
}

/// Bytes reserved for one write. Dropped without [`Reservation::keep`], it gives them back.
#[derive(Debug)]
pub(super) struct Reservation {
    count: Arc<Mutex<Count>>,
    bytes: u64,
    replaced_bytes: u64,
    kept: bool,
}

impl Reservation {
    /// The write succeeded: the bytes of the replaced object are freed.
    pub(super) fn keep(mut self) {
        self.kept = true;
        let mut count = lock(&self.count);
        count.reserved = count.reserved.saturating_sub(self.bytes);
        count.stored = count
            .stored
            .saturating_add(self.bytes)
            .saturating_sub(self.replaced_bytes);
        if let Some(written) = &mut count.since_listing {
            *written = written.saturating_add(self.bytes);
        }
    }
}

impl StoreRoom for Reservation {
    fn keep(self: Box<Self>) {
        Self::keep(*self);
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.kept {
            let mut count = lock(&self.count);
            count.reserved = count.reserved.saturating_sub(self.bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(maximum: u64, used: u64) -> Cap {
        Cap::new(MaxBytes::new(maximum).unwrap(), used)
    }

    #[test]
    fn cch_5_4b_a_listing_sets_the_count_with_what_was_written_meanwhile() {
        let cap = cap(100, 90);
        let before = cap.reserve(5, 0).unwrap();
        let listing = cap.recount();
        before.keep();
        let pending = cap.reserve(3, 0).unwrap();
        assert_eq!(cap.fill().used_bytes, 98);
        listing.ended(20);
        assert_eq!(cap.fill().used_bytes, 28, "20 listed, 5 written, 3 pending");
        pending.keep();
        cap.release(20);
        assert_eq!(cap.fill().used_bytes, 8);
    }

    #[test]
    fn cch_5_4_an_empty_object_is_written_in_a_full_place() {
        let full = cap(100, 130);
        assert!(
            full.reserve(0, 0).is_ok(),
            "the claim of the pass that makes room"
        );
        assert_eq!(full.reserve(1, 0).unwrap_err(), Full);
    }

    #[test]
    fn cch_5_4b_an_entry_and_those_in_course_stay_within_80_percent() {
        let cap = cap(1_000, 0);
        let first = cap.reserve_entry(500).unwrap();
        assert!(cap.reserve_entry(301).is_none(), "with that in course");
        let second = cap.reserve_entry(300).unwrap();
        first.keep();
        assert!(cap.reserve_entry(1).is_none());
        assert!(
            cap.reserve(200, 0).is_ok(),
            "the room of the closed sessions"
        );
        drop(second);
        assert!(cap.reserve_entry(300).is_some(), "given back");
    }

    #[test]
    fn cch_5_4b_a_listing_that_fails_leaves_the_count() {
        let cap = cap(100, 90);
        drop(cap.recount());
        assert_eq!(cap.fill().used_bytes, 90);
        cap.recount().ended(10);
        assert_eq!(cap.fill().used_bytes, 10);
    }
}
