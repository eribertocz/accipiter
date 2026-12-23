//! The limits component: the interface of [`RequestLimits`] over the one lane of 0.3.0.

use std::sync::Arc;

use accipiter_ports::{
    Clock, ConcurrencySlot, ExecutionLimits, LimitRejection, LimitedUser, PlanLimits, RequestLimits,
};

use crate::{ConcurrentRequests, LaneLimits, RequestRate};

/// The limits of every request: in 0.3.0 one lane serves every request with the general limits
/// (LIM-1.1).
pub struct Limits {
    lane: LaneLimits,
    rate: RequestRate,
    concurrent: ConcurrentRequests,
    clock: Arc<dyn Clock>,
}

impl Limits {
    /// The limits of `lane`, timed by `clock` (ENG-4.2).
    #[must_use]
    pub fn new(lane: LaneLimits, clock: Arc<dyn Clock>) -> Self {
        Self {
            rate: RequestRate::new(lane.requests_per_minute),
            concurrent: ConcurrentRequests::new(lane.concurrent_requests),
            lane,
            clock,
        }
    }
}

impl RequestLimits for Limits {
    fn admit_rate(&self, user: &LimitedUser) -> Result<(), LimitRejection> {
        self.rate.admit(user, self.clock.now_monotonic())
    }

    fn admit_lists(&self, user: &LimitedUser, lists: usize) -> Result<(), LimitRejection> {
        self.rate
            .admit_more(user, lists, self.clock.now_monotonic())
    }

    fn admit_concurrent(&self, user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection> {
        self.concurrent.admit(user)
    }

    fn execution_limits(&self, _user: &LimitedUser, plan: PlanLimits) -> ExecutionLimits {
        self.lane.execution_limits(plan)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::num::NonZeroU64;
    use std::time::Duration;

    use accipiter_ports::{
        ByteSize, Identity, IssuerId, Lane, Scope, Subject, TestClock, UserType, UtcTimestamp,
    };

    use super::*;

    const LANE: LaneLimits = LaneLimits {
        timeout: Duration::from_secs(30),
        max_rows: 1_000,
        max_result_bytes: ByteSize::new(1 << 20),
        requests_per_minute: NonZeroU64::MIN.saturating_add(1),
        concurrent_requests: NonZeroU64::MIN,
        worker_memory: ByteSize::new(4 << 30),
        worker_temp: ByteSize::new(8 << 30),
    };

    fn identity(roles: &[&str], scopes: &[Scope], attribute: &str) -> Identity {
        Identity {
            issuer_id: IssuerId::new("company".to_owned()).unwrap(),
            subject: Subject::new("alice".to_owned()).unwrap(),
            user_type: UserType::Internal,
            lane: Lane::new("screen".to_owned()),
            scopes: scopes.iter().copied().collect(),
            roles: roles.iter().map(|role| (*role).to_owned()).collect(),
            attributes: BTreeMap::from([("region".to_owned(), serde_json::Value::from(attribute))]),
            actor: None,
            token_id: None,
            expires_at: UtcTimestamp::from_unix_nanoseconds(0),
        }
    }

    fn limits() -> (Limits, Arc<TestClock>) {
        let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
        (Limits::new(LANE, clock.clone()), clock)
    }

    #[test]
    fn lim_1_4_roles_scopes_and_attributes_never_change_a_decision() {
        let (limits, _clock) = limits();
        let plain = identity(&[], &[], "north");
        let powerful = identity(&["administrator"], &Scope::ALL, "south");
        assert_eq!(LimitedUser::of(&plain), LimitedUser::of(&powerful));
        assert_eq!(limits.admit_rate(&LimitedUser::of(&plain)), Ok(()));
        assert_eq!(limits.admit_rate(&LimitedUser::of(&powerful)), Ok(()));
        assert!(limits.admit_rate(&LimitedUser::of(&powerful)).is_err());
        let _slot = limits.admit_concurrent(&LimitedUser::of(&plain)).unwrap();
        assert!(
            limits
                .admit_concurrent(&LimitedUser::of(&powerful))
                .is_err()
        );
        assert_eq!(
            limits.execution_limits(&LimitedUser::of(&plain), PlanLimits::default()),
            limits.execution_limits(&LimitedUser::of(&powerful), PlanLimits::default())
        );
    }

    #[test]
    fn lim_1_4_no_limit_code_is_unauthenticated_or_forbidden() {
        use accipiter_contracts::codes::ErrorCode;
        use accipiter_contracts::documents::error::ErrorClass;

        let limit_codes: Vec<ErrorCode> = ErrorCode::ALL
            .iter()
            .copied()
            .filter(|code| code.text().split('_').nth(1) == Some("LIM"))
            .collect();
        assert_ne!(limit_codes.len(), 0);
        for code in limit_codes {
            assert!(
                !matches!(
                    code.class(),
                    ErrorClass::Unauthenticated | ErrorClass::Forbidden
                ),
                "{}",
                code.text()
            );
        }
    }

    #[test]
    fn lim_4_2_the_component_counts_with_the_injected_clock() {
        let (limits, clock) = limits();
        let alice = LimitedUser::of(&identity(&[], &[], "north"));
        limits.admit_rate(&alice).unwrap();
        clock.advance(Duration::from_millis(20_500));
        limits.admit_rate(&alice).unwrap();
        assert_eq!(
            limits.admit_rate(&alice),
            Err(LimitRejection::Rate {
                retry_after_seconds: 40
            })
        );
        clock.advance(Duration::from_millis(39_500));
        assert_eq!(limits.admit_rate(&alice), Ok(()));
    }

    #[test]
    fn lim_1_2_no_plan_raises_the_limits_of_the_lane() {
        let (limits, _clock) = limits();
        let alice = LimitedUser::of(&identity(&[], &[], "north"));
        let plan = PlanLimits {
            timeout: Some(Duration::MAX),
            max_rows: Some(u64::MAX),
        };
        let execution = limits.execution_limits(&alice, plan);
        assert_eq!(execution.timeout(), Duration::from_secs(30));
        assert_eq!(execution.max_rows(), 1_000);
    }
    #[test]
    fn ops_3_1_each_replica_counts_its_own_per_minute_and_concurrency_limits() {
        let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
        let first = Limits::new(LANE, clock.clone());
        let second = Limits::new(LANE, clock);
        let alice = LimitedUser::of(&identity(&[], &[], "north"));
        first.admit_rate(&alice).unwrap();
        first.admit_rate(&alice).unwrap();
        assert!(first.admit_rate(&alice).is_err());
        let _held = first.admit_concurrent(&alice).unwrap();
        assert!(first.admit_concurrent(&alice).is_err());
        assert_eq!(
            second.admit_rate(&alice),
            Ok(()),
            "the whole limit, not a share"
        );
        assert_eq!(second.admit_rate(&alice), Ok(()));
        assert!(second.admit_rate(&alice).is_err());
        let _other = second.admit_concurrent(&alice).unwrap();
        assert!(first.admit_rate(&alice).is_err(), "nothing was shared");
    }
}
