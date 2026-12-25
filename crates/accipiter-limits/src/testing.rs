//! What the tests of this crate share: settings, users, and a monitor that keeps its reports.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::{
    ByteSize, CircuitChange, Identity, IssuerId, Lane, LimitedUser, LimitsMonitor, MemoryBudget,
    Subject, UserType, UtcTimestamp,
};

use crate::{CircuitSettings, LaneLimits, LaneSettings, LimitsSettings};

/// General limits that no test reaches.
pub const WIDE: LaneLimits = LaneLimits {
    timeout: Duration::from_secs(30),
    max_rows: 1_000,
    max_result_bytes: ByteSize::new(1 << 20),
    requests_per_minute: NonZeroU64::MAX,
    concurrent_requests: NonZeroU64::MAX,
    worker_memory: ByteSize::new(1 << 30),
    worker_temp: ByteSize::new(4 << 30),
};

/// `number`, which is not zero.
pub fn count(number: u64) -> NonZeroU64 {
    NonZeroU64::new(number).unwrap()
}

/// `lanes`, each with `workers` processes and the queue of `screen` by default, and the default
/// circuit breakers (LIM-2.4a, LIM-9.2, LIM-9.3).
pub fn settings(lanes: &[(&str, LaneLimits)], workers: u64) -> LimitsSettings {
    let lane = |limits: LaneLimits| LaneSettings {
        limits,
        workers: count(workers),
        worker_threads: NonZeroU32::MIN,
        daily_quota_seconds: None,
        queue_length: count(60),
        queue_wait: Duration::from_secs(10),
    };
    let lanes = lanes.iter();
    LimitsSettings {
        defaults: WIDE,
        lanes: lanes
            .map(|(name, limits)| (Lane::new((*name).to_owned()), lane(*limits)))
            .collect(),
        overrides: Vec::new(),
        sources: BTreeMap::new(),
        circuit: CircuitSettings {
            failures_to_open: count(5),
            probe_interval: Duration::from_secs(10),
        },
        memory: MemoryBudget {
            declared_bytes: 3 << 30,
            budget_bytes: None,
        },
    }
}

/// The user `subject` in `lane`.
pub fn user(subject: &str, lane: &str) -> LimitedUser {
    LimitedUser::of(&Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new(subject.to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new(lane.to_owned()),
        scopes: BTreeSet::new(),
        roles: BTreeSet::new(),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(0),
    })
}

/// A set of sources.
pub fn sources(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// A monitor that keeps what it is told.
#[derive(Default)]
pub struct Reports {
    occupancy: Mutex<BTreeMap<String, (u64, u64)>>,
    waits: Mutex<Vec<(String, Duration)>>,
    circuits: Mutex<Vec<CircuitChange>>,
}

impl Reports {
    /// The processes that run and the requests that wait in `lane`, as last told.
    pub fn occupancy_of(&self, lane: &str) -> Option<(u64, u64)> {
        self.occupancy.lock().unwrap().get(lane).copied()
    }

    /// Every wait told, in order.
    pub fn waits(&self) -> Vec<(String, Duration)> {
        self.waits.lock().unwrap().clone()
    }

    /// Every circuit breaker that opened or closed, in order.
    pub fn circuits(&self) -> Vec<CircuitChange> {
        self.circuits.lock().unwrap().clone()
    }
}

impl LimitsMonitor for Reports {
    fn occupancy(&self, lane: &Lane, busy: u64, queued: u64) {
        let mut occupancy = self
            .occupancy
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        occupancy.insert(lane.as_str().to_owned(), (busy, queued));
    }

    fn waited(&self, lane: &Lane, wait: Duration) {
        let mut waits = self.waits.lock().unwrap_or_else(PoisonError::into_inner);
        waits.push((lane.as_str().to_owned(), wait));
    }

    fn circuit(&self, change: &CircuitChange) {
        let mut circuits = self.circuits.lock().unwrap_or_else(PoisonError::into_inner);
        circuits.push(change.clone());
    }

    fn declared(&self, _source: &str) {}
}
