//! The simultaneous requests of each user in a lane (LIM-4.1, LIM-4.3).

use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{ConcurrencySlot, LimitRejection, LimitedUser};

/// The requests of each user in a lane that are queued, executing or being delivered (LIM-4.3).
/// The maximum comes with each request, because it may be of its user alone (LIM-4.6).
#[derive(Debug, Default)]
pub struct ConcurrentRequests {
    taken: Arc<Mutex<BTreeMap<LimitedUser, u64>>>,
}

impl ConcurrentRequests {
    /// Takes a slot of `user`, who may hold `maximum` at once, until the slot is dropped.
    ///
    /// # Errors
    ///
    /// [`LimitRejection::Concurrency`] when the user already holds the maximum.
    pub fn admit(
        &self,
        user: &LimitedUser,
        maximum: NonZeroU64,
    ) -> Result<ConcurrencySlot, LimitRejection> {
        {
            let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
            let count = taken.entry(user.clone()).or_insert(0);
            if *count >= maximum.get() {
                return Err(LimitRejection::Concurrency);
            }
            *count += 1;
        }
        let taken = Arc::clone(&self.taken);
        let user = user.clone();
        Ok(ConcurrencySlot::new(Box::new(move || {
            release(&taken, &user);
        })))
    }

    /// The slots that `user` holds now (LIM-11.1).
    #[must_use]
    pub fn count(&self, user: &LimitedUser) -> u64 {
        let taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        taken.get(user).copied().unwrap_or(0)
    }

    /// The requests of every user, queued or executing.
    #[must_use]
    pub fn total(&self) -> u64 {
        let taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        taken.values().sum()
    }
}

/// Frees one slot of `user`, and forgets the user when it holds none.
fn release(taken: &Mutex<BTreeMap<LimitedUser, u64>>, user: &LimitedUser) {
    let mut taken = taken.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(count) = taken.get_mut(user) {
        *count = count.saturating_sub(1);
        if *count == 0 {
            taken.remove(user);
        }
    }
}

#[cfg(test)]
mod tests {
    use accipiter_ports::{IssuerId, Lane, Subject};

    use super::*;

    fn user(subject: &str, lane: &str) -> LimitedUser {
        LimitedUser::new(
            IssuerId::new("company".to_owned()).unwrap(),
            Subject::new(subject.to_owned()).unwrap(),
            Lane::new(lane.to_owned()),
        )
    }

    /// The requests of users who may all hold `maximum` at once.
    struct Limited {
        requests: ConcurrentRequests,
        maximum: NonZeroU64,
    }

    impl Limited {
        fn admit(&self, user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection> {
            self.requests.admit(user, self.maximum)
        }
    }

    fn concurrent(maximum: u64) -> Limited {
        Limited {
            requests: ConcurrentRequests::default(),
            maximum: NonZeroU64::new(maximum).unwrap(),
        }
    }

    #[test]
    fn lim_4_3_over_the_maximum_the_request_receives_acc_lim_concurrency() {
        let limit = concurrent(2);
        let alice = user("alice", "screen");
        let first = limit.admit(&alice).unwrap();
        let _second = limit.admit(&alice).unwrap();
        assert_eq!(limit.requests.count(&alice), 2);
        let refused = limit.admit(&alice).unwrap_err();
        assert_eq!(refused.code().text(), "ACC_LIM_CONCURRENCY");
        assert_eq!(refused.retry_after_seconds(), Some(1));
        drop(first);
        assert!(limit.admit(&alice).is_ok());
    }

    #[test]
    fn lim_4_3_a_slot_is_held_until_the_request_ends() {
        let limit = concurrent(1);
        let alice = user("alice", "screen");
        let slot = limit.admit(&alice).unwrap();
        for _ in 0..3 {
            assert_eq!(
                limit.admit(&alice).unwrap_err(),
                LimitRejection::Concurrency
            );
        }
        drop(slot);
        let _again = limit.admit(&alice).unwrap();
    }

    #[test]
    fn lim_4_1_simultaneous_requests_are_counted_per_user_and_lane() {
        let limit = concurrent(1);
        let _alice = limit.admit(&user("alice", "screen")).unwrap();
        let _bob = limit.admit(&user("bob", "screen")).unwrap();
        let _other_lane = limit.admit(&user("alice", "agents")).unwrap();
        assert!(limit.admit(&user("alice", "screen")).is_err());
    }
}
