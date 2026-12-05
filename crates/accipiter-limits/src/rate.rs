//! The requests per minute of each user in a lane (LIM-4.1, LIM-4.2).

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU64;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::{LimitRejection, LimitedUser, MonotonicInstant};

/// The sliding window of the requests per minute (LIM-4.2).
pub const RATE_WINDOW: Duration = Duration::from_secs(60);

/// The requests per minute of each user in a lane, over a window that slides over the last 60
/// seconds (LIM-4.2).
///
/// Every admitted request counts and a rejected one does not. Users with no request in the
/// window are forgotten.
#[derive(Debug)]
pub struct RequestRate {
    maximum: NonZeroU64,
    counted: Mutex<BTreeMap<LimitedUser, VecDeque<MonotonicInstant>>>,
}

impl RequestRate {
    /// Counts at most `maximum` requests per user and lane in the window.
    #[must_use]
    pub const fn new(maximum: NonZeroU64) -> Self {
        Self {
            maximum,
            counted: Mutex::new(BTreeMap::new()),
        }
    }

    /// Admits and counts a request of `user` at `now`, an instant of the injected clock.
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Rate`] when the window already holds the maximum, with the whole
    /// seconds, rounded up, until the oldest counted request leaves it. The request is not
    /// counted.
    pub fn admit(&self, user: &LimitedUser, now: MonotonicInstant) -> Result<(), LimitRejection> {
        let mut counted = self.counted.lock().unwrap_or_else(PoisonError::into_inner);
        counted.retain(|_, instants| {
            forget_left(instants, now);
            !instants.is_empty()
        });
        let instants = counted.entry(user.clone()).or_default();
        let full = u64::try_from(instants.len()).map_or(true, |len| len >= self.maximum.get());
        match instants.front() {
            Some(&oldest) if full => Err(LimitRejection::Rate {
                retry_after_seconds: seconds_rounded_up(
                    RATE_WINDOW.saturating_sub(now.duration_since(oldest)),
                ),
            }),
            _ => {
                instants.push_back(now);
                Ok(())
            }
        }
    }
}

/// Drops the instants that have left the window at `now`.
fn forget_left(instants: &mut VecDeque<MonotonicInstant>, now: MonotonicInstant) {
    while instants
        .front()
        .is_some_and(|&oldest| now.duration_since(oldest) >= RATE_WINDOW)
    {
        instants.pop_front();
    }
}

/// The whole seconds of `duration`, rounded up.
fn seconds_rounded_up(duration: Duration) -> u64 {
    duration
        .as_secs()
        .saturating_add(u64::from(duration.subsec_nanos() > 0))
}

#[cfg(test)]
mod tests {
    use accipiter_ports::{Clock, IssuerId, Lane, Subject, TestClock, UtcTimestamp};

    use super::*;

    fn user(subject: &str, lane: &str) -> LimitedUser {
        LimitedUser::new(
            IssuerId::new("company".to_owned()).unwrap(),
            Subject::new(subject.to_owned()).unwrap(),
            Lane::new(lane.to_owned()),
        )
    }

    fn rate(maximum: u64) -> RequestRate {
        RequestRate::new(NonZeroU64::new(maximum).unwrap())
    }

    fn clock() -> TestClock {
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(
            1_800_000_000_000_000_000,
        ))
    }

    #[test]
    fn lim_4_2_the_request_over_the_maximum_receives_acc_lim_rate() {
        let clock = clock();
        let rate = rate(120);
        let alice = user("alice", "screen");
        for _ in 0..120 {
            assert_eq!(rate.admit(&alice, clock.now_monotonic()), Ok(()));
            clock.advance(Duration::from_millis(100));
        }
        let refused = rate.admit(&alice, clock.now_monotonic()).unwrap_err();
        assert_eq!(refused.code().text(), "ACC_LIM_RATE");
        assert_eq!(
            refused,
            LimitRejection::Rate {
                retry_after_seconds: 48
            }
        );
    }

    #[test]
    fn lim_4_2_retry_after_is_rounded_up_until_the_oldest_leaves() {
        let clock = clock();
        let rate = rate(1);
        let alice = user("alice", "screen");
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        clock.advance(Duration::from_millis(59_001));
        assert_eq!(
            rate.admit(&alice, clock.now_monotonic()),
            Err(LimitRejection::Rate {
                retry_after_seconds: 1
            })
        );
        clock.advance(Duration::from_millis(998));
        assert_eq!(
            rate.admit(&alice, clock.now_monotonic()),
            Err(LimitRejection::Rate {
                retry_after_seconds: 1
            })
        );
        clock.advance(Duration::from_millis(1));
        assert_eq!(rate.admit(&alice, clock.now_monotonic()), Ok(()));
    }

    #[test]
    fn lim_4_2_the_window_slides_and_rejected_requests_do_not_count() {
        let clock = clock();
        let rate = rate(2);
        let alice = user("alice", "screen");
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        clock.advance(Duration::from_secs(30));
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        for _ in 0..10 {
            clock.advance(Duration::from_secs(1));
            assert!(rate.admit(&alice, clock.now_monotonic()).is_err());
        }
        clock.advance(Duration::from_secs(20));
        assert_eq!(rate.admit(&alice, clock.now_monotonic()), Ok(()));
        assert_eq!(
            rate.admit(&alice, clock.now_monotonic()),
            Err(LimitRejection::Rate {
                retry_after_seconds: 30
            })
        );
    }

    #[test]
    fn lim_4_1_each_user_and_lane_is_counted_apart() {
        let clock = clock();
        let rate = rate(1);
        let now = clock.now_monotonic();
        assert_eq!(rate.admit(&user("alice", "screen"), now), Ok(()));
        assert_eq!(rate.admit(&user("bob", "screen"), now), Ok(()));
        assert_eq!(rate.admit(&user("alice", "agents"), now), Ok(()));
        let other_issuer = LimitedUser::new(
            IssuerId::new("partner".to_owned()).unwrap(),
            Subject::new("alice".to_owned()).unwrap(),
            Lane::new("screen".to_owned()),
        );
        assert_eq!(rate.admit(&other_issuer, now), Ok(()));
        assert!(rate.admit(&user("alice", "screen"), now).is_err());
    }
}
