//! A replica of the tests that has only its limits and a work place: its executions are the
//! advances of an injected clock.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

use accipiter_limits::{DailyQuota, Limits, LimitsSettings, QuotaSharing};
use accipiter_ports::{
    AskedTurn, IssuerId, Lane, LimitedUser, RequestLimits as _, SourceAnswer, Subject, TestClock,
};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::places::WorkPlace;

use super::ReplicaQuota;
use crate::telemetry::metrics::LimitsMetrics;

/// The limits of a replica, with a quota of one hour in each lane, and what shares it.
pub struct Counting {
    limits: Limits,
    /// What a replica of the program shares.
    pub sharing: Arc<ReplicaQuota>,
    clock: Arc<TestClock>,
}

/// The user `subject` in the lane `screen`.
pub fn user(subject: &str) -> LimitedUser {
    LimitedUser::new(
        IssuerId::new("company".to_owned()).unwrap(),
        Subject::new(subject.to_owned()).unwrap(),
        Lane::new("screen".to_owned()),
    )
}

impl Counting {
    /// The replica whose start is `name`, with the lanes of `settings`, over `work`.
    pub fn new(
        settings: &LimitsSettings,
        work: &'static WorkPlace,
        clock: &Arc<TestClock>,
        name: &str,
    ) -> Self {
        let mut settings = settings.clone();
        for (_, lane) in &mut settings.lanes {
            lane.daily_quota_seconds = NonZeroU64::new(3_600);
        }
        let digests = Arc::new(OwnerDigestKey::new(&[0x4f; 32]));
        let quota = Arc::new(DailyQuota::new(
            "UTC",
            digests,
            Arc::clone(clock) as _,
            Arc::new(|_: &str| {}),
        ));
        let limits = Limits::new(&settings, Arc::clone(clock) as _, Arc::new(LimitsMetrics));
        Self {
            limits: limits.with_quota(Arc::clone(&quota)),
            sharing: Arc::new(QuotaSharing::new(work, quota, name.to_owned())),
            clock: Arc::clone(clock),
        }
    }

    /// Runs a query of `user` that takes a second.
    pub fn run(&self, user: &LimitedUser) {
        let asked = self.limits.ask_turn(user, &BTreeSet::new()).unwrap();
        let AskedTurn::Now(mut turn) = asked else {
            panic!("a process is free");
        };
        turn.begin();
        self.clock.advance(Duration::from_secs(1));
        turn.end(SourceAnswer::Answered);
    }

    /// The seconds that `user` consumed today, as this replica knows.
    pub fn used(&self, user: &LimitedUser) -> u64 {
        let consumption = self.limits.standing(user).consumption;
        consumption.quota_seconds_used.unwrap()
    }
}
