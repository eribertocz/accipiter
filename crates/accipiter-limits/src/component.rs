//! The limits component: the interface of [`RequestLimits`] over the lanes of a replica.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use accipiter_ports::{
    AskedTurn, Clock, ConcurrencySlot, ExecutionLimits, Lane, LaneStatus, LimitRejection,
    LimitedUser, LimitsMonitor, LimitsReading, LimitsStatus, MemoryBudget, PlanLimits,
    RequestLimits,
};

use crate::queue::Turns;
use crate::{ConcurrentRequests, LaneLimits, LimitsSettings, RequestRate};

/// The limits of every request: those of its lane at stage 3 (LIM-3.1), and its turn in the worker
/// processes of the lane at stage 7 (LIM-3.2).
pub struct Limits {
    lanes: BTreeMap<Lane, Admission>,
    /// The admission in a lane without worker processes, with the general limits (LIM-2.7).
    others: Admission,
    /// The lanes with worker processes, in the order of LIM-2.1.
    order: Vec<Lane>,
    turns: Turns,
    memory: MemoryBudget,
    clock: Arc<dyn Clock>,
}

/// What a lane admits of each user.
struct Admission {
    limits: LaneLimits,
    rate: RequestRate,
    concurrent: ConcurrentRequests,
}

impl Admission {
    fn of(limits: LaneLimits) -> Self {
        Self {
            rate: RequestRate::new(limits.requests_per_minute),
            concurrent: ConcurrentRequests::new(limits.concurrent_requests),
            limits,
        }
    }
}

impl Limits {
    /// The limits of `settings`, timed by `clock` (ENG-4.2), which report what happens in the
    /// lanes to `monitor`.
    #[must_use]
    pub fn new(
        settings: &LimitsSettings,
        clock: Arc<dyn Clock>,
        monitor: Arc<dyn LimitsMonitor>,
    ) -> Self {
        let lanes = settings.lanes.iter();
        let admission = |(lane, settings): &(Lane, crate::LaneSettings)| {
            (lane.clone(), Admission::of(settings.limits))
        };
        Self {
            lanes: lanes.clone().map(admission).collect(),
            others: Admission::of(settings.defaults),
            order: lanes.map(|(lane, _)| lane.clone()).collect(),
            turns: Turns::new(settings, Arc::clone(&clock), monitor),
            memory: settings.memory,
            clock,
        }
    }

    fn lane(&self, user: &LimitedUser) -> &Admission {
        self.lanes.get(user.lane()).unwrap_or(&self.others)
    }
}

impl RequestLimits for Limits {
    fn admit_rate(&self, user: &LimitedUser) -> Result<(), LimitRejection> {
        self.lane(user).rate.admit(user, self.clock.now_monotonic())
    }

    fn admit_lists(&self, user: &LimitedUser, lists: usize) -> Result<(), LimitRejection> {
        self.lane(user)
            .rate
            .admit_more(user, lists, self.clock.now_monotonic())
    }

    fn admit_concurrent(&self, user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection> {
        let lane = self.lane(user);
        lane.concurrent
            .admit(user)
            .inspect_err(|_| lane.rate.take_back(user))
    }

    fn execution_limits(&self, user: &LimitedUser, plan: PlanLimits) -> ExecutionLimits {
        self.lane(user).limits.execution_limits(plan)
    }

    fn ask_turn(
        &self,
        user: &LimitedUser,
        sources: &BTreeSet<String>,
    ) -> Result<AskedTurn, LimitRejection> {
        self.turns.ask(user, sources)
    }
}

impl LimitsReading for Limits {
    fn status(&self) -> LimitsStatus {
        let status = |lane: &Lane| {
            let (settings, occupancy) = self.turns.occupancy(lane)?;
            Some(LaneStatus {
                lane: lane.clone(),
                workers: settings.workers.get(),
                busy: occupancy.busy,
                queued: occupancy.queued,
                queue_length: settings.queue_length.get(),
                in_progress: self.lanes.get(lane)?.concurrent.total(),
            })
        };
        LimitsStatus {
            lanes: self.order.iter().filter_map(status).collect(),
            memory: self.memory,
            circuit_breakers: self.turns.circuits(),
        }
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
    use crate::testing::{Reports, settings};

    /// The lane `agents`: one more request per minute than [`LANE`].
    const AGENTS: LaneLimits = LaneLimits {
        requests_per_minute: NonZeroU64::MIN.saturating_add(2),
        ..LANE
    };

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
        (limits_at(&clock), clock)
    }

    fn limits_at(clock: &Arc<TestClock>) -> Limits {
        let settings = settings(&[("screen", LANE), ("agents", AGENTS)], 1);
        Limits::new(&settings, clock.clone(), Arc::new(Reports::default()))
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
        let first = limits_at(&clock);
        let second = limits_at(&clock);
        let alice = LimitedUser::of(&identity(&[], &[], "north"));
        first.admit_rate(&alice).unwrap();
        let _held = first.admit_concurrent(&alice).unwrap();
        first.admit_rate(&alice).unwrap();
        assert!(first.admit_concurrent(&alice).is_err());
        first.admit_rate(&alice).unwrap();
        assert!(first.admit_rate(&alice).is_err());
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

    #[test]
    fn lim_2_2_each_lane_counts_its_own_requests_with_its_own_limits() {
        let (limits, _clock) = limits();
        let person = identity(&[], &[], "north");
        let assistant = Identity {
            lane: Lane::new("agents".to_owned()),
            ..person.clone()
        };
        let (person, assistant) = (LimitedUser::of(&person), LimitedUser::of(&assistant));
        let admitted = |user| (0..5).filter(|_| limits.admit_rate(user).is_ok()).count();
        assert_eq!((admitted(&person), admitted(&assistant)), (2, 3));
        let _held = limits.admit_concurrent(&person).unwrap();
        assert!(limits.admit_concurrent(&assistant).is_ok());
    }

    #[test]
    fn dis_9_1a_the_lists_of_a_search_count_in_the_rate_of_the_lane_of_the_user() {
        let (limits, clock) = limits();
        let person = identity(&[], &[], "north");
        let assistant = LimitedUser::of(&Identity {
            lane: Lane::new("agents".to_owned()),
            ..person.clone()
        });
        let person = LimitedUser::of(&person);
        for user in [&person, &assistant] {
            limits.admit_rate(user).unwrap();
        }
        // Two more fit in the three a minute of `agents` and not in the two of `screen`.
        assert_eq!(limits.admit_lists(&assistant, 2), Ok(()));
        assert!(limits.admit_rate(&assistant).is_err());
        let refused = LimitRejection::Rate {
            retry_after_seconds: 60,
        };
        assert_eq!(limits.admit_lists(&person, 2), Err(refused));
        clock.advance(Duration::from_secs(60));
        assert_eq!(limits.admit_rate(&assistant), Ok(()));
    }

    // Covers: behavior/limits/lanes-and-fairness.md#1
    #[test]
    fn lim_3_1_a_request_refused_for_its_concurrency_does_not_count_in_the_rate() {
        let (limits, _clock) = limits();
        let alice = LimitedUser::of(&identity(&[], &[], "north"));
        limits.admit_rate(&alice).unwrap();
        let held = limits.admit_concurrent(&alice).unwrap();
        for _ in 0..3 {
            limits.admit_rate(&alice).unwrap();
            assert!(limits.admit_concurrent(&alice).is_err());
        }
        drop(held);
        limits.admit_rate(&alice).unwrap();
        assert!(limits.admit_rate(&alice).is_err(), "two in all");
    }

    #[test]
    fn lim_11_4a_the_status_holds_the_lanes_the_memory_and_the_circuit_breakers() {
        let (limits, _clock) = limits();
        let alice = LimitedUser::of(&identity(&[], &[], "north"));
        let sources = BTreeSet::from(["gold".to_owned()]);
        let _slot = limits.admit_concurrent(&alice).unwrap();
        let _running = limits.ask_turn(&alice, &sources).unwrap();
        let _waiting = [(); 2].map(|()| limits.ask_turn(&alice, &sources).unwrap());
        let status = limits.status();
        let lane = |name: &str, busy, queued, in_progress| LaneStatus {
            lane: Lane::new(name.to_owned()),
            workers: 1,
            busy,
            queued,
            queue_length: 60,
            in_progress,
        };
        assert_eq!(
            status.lanes,
            [lane("screen", 1, 2, 1), lane("agents", 0, 0, 0)]
        );
        assert_eq!(status.memory.budget_bytes, None);
        assert_eq!(status.circuit_breakers.len(), 1);
        assert_eq!(status.circuit_breakers[0].source, "gold");
        assert!(!status.circuit_breakers[0].is_open());
    }
}
