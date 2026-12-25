//! The requests per minute of each user in a lane (LIM-4.1, LIM-4.2).

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU64;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{LimitRejection, LimitedUser, MonotonicInstant};

/// The sliding window of the requests per minute (LIM-4.2).
pub const RATE_WINDOW: Duration = Duration::from_secs(60);

/// The instants of the requests of each user in the window, the oldest first.
type Counted = BTreeMap<LimitedUser, VecDeque<MonotonicInstant>>;

/// The requests per minute of each user in a lane, over a window that slides over the last 60
/// seconds (LIM-4.2).
///
/// Every admitted request counts and a rejected one does not. Users with no request in the
/// window are forgotten. The maximum comes with each request, because it may be of its user alone
/// (LIM-4.6).
#[derive(Debug, Default)]
pub struct RequestRate {
    counted: Mutex<Counted>,
}

impl RequestRate {
    /// Admits and counts a request of `user`, who may make `maximum` in the window, at `now`, an
    /// instant of the injected clock.
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Rate`] when the window already holds the maximum, with the whole
    /// seconds, rounded up, until the oldest counted request leaves it. The request is not
    /// counted.
    pub fn admit(
        &self,
        user: &LimitedUser,
        maximum: NonZeroU64,
        now: MonotonicInstant,
    ) -> Result<(), LimitRejection> {
        let mut counted = self.counted_at(now);
        let instants = counted.entry(user.clone()).or_default();
        let full = u64::try_from(instants.len()).map_or(true, |len| len >= maximum.get());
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

    /// Counts `more` requests of `user`, who may make `maximum` in the window, at `now`, beside
    /// the last one admitted, in one step.
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Rate`] when they do not all fit in the window, with the whole seconds,
    /// rounded up, until they and the last one admitted do. None of them is counted, nor that
    /// last one.
    pub fn admit_more(
        &self,
        user: &LimitedUser,
        maximum: NonZeroU64,
        more: usize,
        now: MonotonicInstant,
    ) -> Result<(), LimitRejection> {
        let maximum = usize::try_from(maximum.get()).unwrap_or(usize::MAX);
        let mut counted = self.counted_at(now);
        let instants = counted.entry(user.clone()).or_default();
        let over = instants.len().saturating_add(more).saturating_sub(maximum);
        let Some(last_to_leave) = over.checked_sub(1) else {
            instants.extend(std::iter::repeat_n(now, more));
            return Ok(());
        };
        instants.pop_back();
        let left = instants.get(last_to_leave).unwrap_or(&now);
        Err(LimitRejection::Rate {
            retry_after_seconds: seconds_rounded_up(
                RATE_WINDOW.saturating_sub(now.duration_since(*left)),
            ),
        })
    }

    /// Counts the last request admitted of `user` no more: another limit refused it (LIM-3.1).
    pub fn take_back(&self, user: &LimitedUser) {
        let mut counted = self.counted.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(instants) = counted.get_mut(user) {
            instants.pop_back();
        }
    }

    /// The requests of `user` in the window at `now` (LIM-11.1).
    #[must_use]
    pub fn count(&self, user: &LimitedUser, now: MonotonicInstant) -> u64 {
        let counted = self.counted_at(now);
        let instants = counted.get(user).map_or(0, VecDeque::len);
        u64::try_from(instants).unwrap_or(u64::MAX)
    }

    /// The requests in the window at `now`, locked.
    fn counted_at(&self, now: MonotonicInstant) -> MutexGuard<'_, Counted> {
        let mut counted = self.counted.lock().unwrap_or_else(PoisonError::into_inner);
        counted.retain(|_, instants| {
            forget_left(instants, now);
            !instants.is_empty()
        });
        counted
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

    /// The requests of users who may all make `maximum` a minute.
    struct Limited {
        rate: RequestRate,
        maximum: NonZeroU64,
    }

    impl Limited {
        fn admit(&self, user: &LimitedUser, now: MonotonicInstant) -> Result<(), LimitRejection> {
            self.rate.admit(user, self.maximum, now)
        }

        fn admit_more(
            &self,
            user: &LimitedUser,
            more: usize,
            now: MonotonicInstant,
        ) -> Result<(), LimitRejection> {
            self.rate.admit_more(user, self.maximum, more, now)
        }
    }

    fn rate(maximum: u64) -> Limited {
        Limited {
            rate: RequestRate::default(),
            maximum: NonZeroU64::new(maximum).unwrap(),
        }
    }

    fn clock() -> TestClock {
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(
            1_800_000_000_000_000_000,
        ))
    }

    // Covers: behavior/limits/basic.md#3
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

    // Covers: behavior/discover/search.md#15
    #[test]
    fn dis_9_1a_the_lists_are_taken_in_one_step_or_not_at_all() {
        let clock = clock();
        let rate = rate(6);
        let alice = user("alice", "screen");
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        clock.advance(Duration::from_secs(10));
        for _ in 0..3 {
            rate.admit(&alice, clock.now_monotonic()).unwrap();
            let refused = rate.admit_more(&alice, 5, clock.now_monotonic());
            let retry_after_seconds = 50;
            assert_eq!(
                refused,
                Err(LimitRejection::Rate {
                    retry_after_seconds
                })
            );
        }
        clock.advance(Duration::from_secs(50));
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        assert_eq!(rate.admit_more(&alice, 5, clock.now_monotonic()), Ok(()));
        assert!(rate.admit(&alice, clock.now_monotonic()).is_err());
    }

    #[test]
    fn dis_9_1a_retry_after_waits_until_every_list_fits() {
        let clock = clock();
        let rate = rate(5);
        let alice = user("alice", "screen");
        for _ in 0..4 {
            rate.admit(&alice, clock.now_monotonic()).unwrap();
            clock.advance(Duration::from_secs(10));
        }
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        let refused = rate.admit_more(&alice, 2, clock.now_monotonic());
        let retry_after_seconds = 30;
        assert_eq!(
            refused,
            Err(LimitRejection::Rate {
                retry_after_seconds
            })
        );
        clock.advance(Duration::from_secs(30));
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        assert_eq!(rate.admit_more(&alice, 2, clock.now_monotonic()), Ok(()));
    }

    #[test]
    fn lim_11_1_the_requests_of_a_user_are_those_still_in_the_window() {
        let clock = clock();
        let rate = rate(2);
        let alice = user("alice", "screen");
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        clock.advance(Duration::from_secs(30));
        rate.admit(&alice, clock.now_monotonic()).unwrap();
        assert!(rate.admit(&alice, clock.now_monotonic()).is_err());
        let count = |subject| {
            let user = user(subject, "screen");
            rate.rate.count(&user, clock.now_monotonic())
        };
        assert_eq!((count("alice"), count("bob")), (2, 0));
        clock.advance(Duration::from_secs(30));
        assert_eq!(count("alice"), 1);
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
