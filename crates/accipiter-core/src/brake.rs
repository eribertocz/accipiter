//! The brake on failed attempts: invalid tokens per network origin, in memory (IDN-11.7).
//!
//! It is counted per replica (OPS-3.1), with the monotonic instants of the injected clock.

mod origin;
mod table;

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::MonotonicInstant;

use origin::NetworkOrigin;
use table::FailureTable;

/// Invalid tokens one origin may have in the window before it is braked (IDN-11.7).
const FAILURES_ALLOWED: usize = 20;

/// The sliding window (IDN-11.7).
const WINDOW: Duration = Duration::from_secs(60);

/// The most origins the brake keeps per replica (IDN-11.7).
const ORIGINS_KEPT: usize = 65_536;

/// The recent invalid tokens of each network origin.
#[derive(Debug)]
pub(crate) struct FailureBrake {
    failures: Mutex<FailureTable>,
}

impl Default for FailureBrake {
    fn default() -> Self {
        Self {
            failures: Mutex::new(FailureTable::new(ORIGINS_KEPT)),
        }
    }
}

impl FailureBrake {
    /// The seconds, rounded up, until the oldest counted failure of the origin of `address`
    /// leaves the window, if that origin already has 20 invalid tokens in it; `None` when it is
    /// not braked.
    pub(crate) fn retry_after_seconds(
        &self,
        address: IpAddr,
        now: MonotonicInstant,
    ) -> Option<u64> {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = failures.failures_mut(NetworkOrigin::from(address))?;
        forget_expired(recent, now);
        if recent.len() < FAILURES_ALLOWED {
            return None;
        }
        let oldest = recent.front()?;
        let remaining = WINDOW.saturating_sub(now.duration_since(*oldest));
        let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        Some(seconds.max(1))
    }

    /// Counts one invalid token from `address` at `now`, against its network origin, and answers
    /// whether that origin becomes braked by it: it now has 20 invalid tokens in the window, so
    /// its next request is braked (IDN-11.7). A braked origin is not counted, since the brake is
    /// checked first, so each time an origin becomes braked is answered once (AUD-2.1).
    pub(crate) fn count_failure(&self, address: IpAddr, now: MonotonicInstant) -> bool {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = failures.push(NetworkOrigin::from(address), now);
        forget_expired(recent, now);
        while recent.len() > FAILURES_ALLOWED {
            recent.pop_front();
        }
        recent.len() == FAILURES_ALLOWED
    }
}

/// Drops the failures that left the window at `now`.
fn forget_expired(recent: &mut VecDeque<MonotonicInstant>, now: MonotonicInstant) {
    while recent
        .front()
        .is_some_and(|failure| now.duration_since(*failure) >= WINDOW)
    {
        recent.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    const ORIGIN: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

    fn at(milliseconds: u64) -> MonotonicInstant {
        MonotonicInstant::from_origin(Duration::from_millis(milliseconds))
    }

    #[test]
    fn idn_11_7_the_21st_attempt_is_braked() {
        let brake = FailureBrake::default();
        for attempt in 0..20 {
            assert_eq!(brake.retry_after_seconds(ORIGIN, at(attempt * 1000)), None);
            brake.count_failure(ORIGIN, at(attempt * 1000));
        }
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(20_000)), Some(40));
        assert_eq!(brake.retry_after_seconds(OTHER, at(20_000)), None);
    }

    #[test]
    fn idn_11_7_retry_after_is_rounded_up_until_the_oldest_failure_leaves() {
        let brake = FailureBrake::default();
        for _ in 0..20 {
            brake.count_failure(ORIGIN, at(500));
        }
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(1_000)), Some(60));
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(60_400)), Some(1));
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(60_500)), None);
    }

    #[test]
    fn idn_11_7_the_window_slides() {
        let brake = FailureBrake::default();
        brake.count_failure(ORIGIN, at(0));
        for _ in 0..19 {
            brake.count_failure(ORIGIN, at(30_000));
        }
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(59_000)), Some(1));
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(60_000)), None);
        brake.count_failure(ORIGIN, at(60_000));
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(61_000)), Some(29));
    }

    #[test]
    fn idn_11_7_21_addresses_of_one_ipv6_64_are_braked_together() {
        let brake = FailureBrake::default();
        for host in 0..20_u16 {
            let address = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 7, 9, host, 0, 0, 1));
            assert_eq!(brake.retry_after_seconds(address, at(0)), None);
            brake.count_failure(address, at(0));
        }
        let twenty_first = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 7, 9, 0xffff, 0, 0, 1));
        assert_eq!(brake.retry_after_seconds(twenty_first, at(1_000)), Some(59));
        let other_network = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 7, 10, 0, 0, 0, 1));
        assert_eq!(brake.retry_after_seconds(other_network, at(1_000)), None);
    }

    #[test]
    fn idn_11_7_ipv4_origins_stay_per_address() {
        let brake = FailureBrake::default();
        for _ in 0..20 {
            brake.count_failure(ORIGIN, at(0));
        }
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(0)), Some(60));
        assert_eq!(brake.retry_after_seconds(OTHER, at(0)), None);
    }

    #[test]
    fn idn_11_7_a_full_brake_forgets_the_origin_whose_latest_failure_is_oldest() {
        let brake = FailureBrake::default();
        for _ in 0..20 {
            brake.count_failure(ORIGIN, at(0));
        }
        for index in 1..ORIGINS_KEPT {
            let octets = (u32::try_from(index).unwrap() + 0x0a00_0000).to_be_bytes();
            brake.count_failure(IpAddr::from(octets), at(10));
        }
        brake.count_failure(ORIGIN, at(20));
        brake.count_failure(OTHER, at(30));
        let kept = brake.failures.lock().unwrap().len();
        assert_eq!(kept, ORIGINS_KEPT);
        assert_eq!(brake.retry_after_seconds(ORIGIN, at(40)), Some(60));
        let mut table = brake.failures.lock().unwrap();
        let forgotten = NetworkOrigin::from(IpAddr::from(0x0a00_0001_u32.to_be_bytes()));
        let next = NetworkOrigin::from(IpAddr::from(0x0a00_0002_u32.to_be_bytes()));
        assert!(table.failures_mut(forgotten).is_none());
        assert!(table.failures_mut(next).is_some());
    }

    #[test]
    fn aud_2_1_an_origin_becomes_braked_at_its_20th_failure_only() {
        let brake = FailureBrake::default();
        let became: Vec<bool> = (0..20)
            .map(|attempt| brake.count_failure(ORIGIN, at(attempt)))
            .collect();
        assert_eq!(became.iter().filter(|became| **became).count(), 1);
        assert!(became[19]);
        assert!(brake.retry_after_seconds(ORIGIN, at(20)).is_some());
        assert!(brake.count_failure(ORIGIN, at(60_000)), "a new braking");
    }
}
