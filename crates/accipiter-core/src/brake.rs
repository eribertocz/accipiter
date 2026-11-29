//! The brake on failed attempts: invalid tokens per network origin, in memory (IDN-11.7).
//!
//! It is counted per replica (OPS-3.1), with the monotonic instants of the injected clock.

use std::collections::{BTreeMap, VecDeque};
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::MonotonicInstant;

/// Invalid tokens one origin may have in the window before it is braked (IDN-11.7).
const FAILURES_ALLOWED: usize = 20;

/// The sliding window (IDN-11.7).
const WINDOW: Duration = Duration::from_secs(60);

/// Origins kept before the brake forgets every origin whose failures all left the window.
const ORIGINS_BEFORE_SWEEP: usize = 4096;

/// The recent invalid tokens of each network origin.
#[derive(Debug, Default)]
pub(crate) struct FailureBrake {
    failures: Mutex<BTreeMap<IpAddr, VecDeque<MonotonicInstant>>>,
}

impl FailureBrake {
    /// The seconds, rounded up, until the oldest counted failure of `origin` leaves the window,
    /// if `origin` already has 20 invalid tokens in it; `None` when it is not braked.
    pub(crate) fn retry_after_seconds(&self, origin: IpAddr, now: MonotonicInstant) -> Option<u64> {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = failures.get_mut(&origin)?;
        forget_expired(recent, now);
        if recent.len() < FAILURES_ALLOWED {
            return None;
        }
        let oldest = recent.front()?;
        let remaining = WINDOW.saturating_sub(now.duration_since(*oldest));
        let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        Some(seconds.max(1))
    }

    /// Counts one invalid token of `origin` at `now`.
    pub(crate) fn count_failure(&self, origin: IpAddr, now: MonotonicInstant) {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        if failures.len() >= ORIGINS_BEFORE_SWEEP {
            failures.retain(|_, recent| {
                forget_expired(recent, now);
                !recent.is_empty()
            });
        }
        let recent = failures.entry(origin).or_default();
        forget_expired(recent, now);
        recent.push_back(now);
        while recent.len() > FAILURES_ALLOWED {
            recent.pop_front();
        }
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
    use std::net::Ipv4Addr;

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
    fn idn_11_7_expired_origins_are_forgotten() {
        let brake = FailureBrake::default();
        for index in 0..ORIGINS_BEFORE_SWEEP {
            let octets = u32::try_from(index).unwrap().to_be_bytes();
            brake.count_failure(IpAddr::from(octets), at(0));
        }
        brake.count_failure(ORIGIN, at(60_000));
        let kept = brake.failures.lock().unwrap().len();
        assert_eq!(kept, 1);
    }
}
