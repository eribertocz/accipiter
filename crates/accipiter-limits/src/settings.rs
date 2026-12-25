//! What the limits component is built from: the lanes that have worker processes, the general
//! limits, the maximum of each source and its circuit breaker, and the memory a replica declares
//! (LIM-2.4, LIM-2.6, LIM-9.1, LIM-9.2).

use std::collections::BTreeMap;
use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use accipiter_ports::{IssuerId, Lane, MemoryBudget};

use crate::LaneLimits;

/// The highest `retry_after_seconds` of an error of the queue **[Default]** (LIM-5.2).
const LONGEST_RETRY_SECONDS: u64 = 60;

/// One lane with worker processes (LIM-2.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneSettings {
    /// The limits of its requests.
    pub limits: LaneLimits,
    /// The number of its worker processes.
    pub workers: NonZeroU64,
    /// The threads of each of them.
    pub worker_threads: NonZeroU32,
    /// The maximum of requests in its queue (LIM-5.1).
    pub queue_length: NonZeroU64,
    /// The maximum wait in its queue (LIM-5.2).
    pub queue_wait: Duration,
    /// The seconds of execution a user of the lane has per day; `None` without a quota
    /// (LIM-2.4a).
    pub daily_quota_seconds: Option<NonZeroU64>,
}

impl LaneSettings {
    /// `retry_after_seconds` of the errors of its queue: the maximum wait, never above
    /// 60 seconds (LIM-5.2).
    pub(crate) fn retry_after_seconds(&self) -> u64 {
        self.queue_wait.as_secs().clamp(1, LONGEST_RETRY_SECONDS)
    }
}

/// When a circuit breaker opens, and how often it lets a probe through (LIM-9.2, LIM-9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CircuitSettings {
    /// The consecutive failures that open it.
    pub failures_to_open: NonZeroU64,
    /// The time between two probes.
    pub probe_interval: Duration,
}

/// The limits the administrator declares for a user or an issuer: an entry of
/// `[[limits.overrides]]` (LIM-4.6). Each value replaces that of the lane.
#[derive(Clone, PartialEq, Eq)]
pub struct LimitOverride {
    /// The issuer.
    pub issuer: IssuerId,
    /// The user; every user of the issuer without one.
    pub subject: Option<String>,
    /// The lane; every lane without one.
    pub lane: Option<Lane>,
    /// The requests per minute.
    pub requests_per_minute: Option<NonZeroU64>,
    /// The simultaneous requests.
    pub concurrent_requests: Option<NonZeroU64>,
    /// The seconds of execution per day.
    pub daily_quota_seconds: Option<NonZeroU64>,
}

/// Without the subject, which is never written nor logged (LIM-4.6, OPS-5.2).
impl fmt::Debug for LimitOverride {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LimitOverride")
            .field("issuer", &self.issuer)
            .field("names_a_subject", &self.subject.is_some())
            .field("lane", &self.lane)
            .finish_non_exhaustive()
    }
}

/// The settings of the limits of a replica.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LimitsSettings {
    /// The general limits, `[limits.defaults]`: those of a request in a lane without worker
    /// processes, `emergency` (LIM-2.7).
    pub defaults: LaneLimits,
    /// The lanes with worker processes, in the order of LIM-2.1.
    pub lanes: Vec<(Lane, LaneSettings)>,
    /// The limits of some users and issuers, in the order of the configuration (LIM-4.6).
    pub overrides: Vec<LimitOverride>,
    /// The declared sources, each with its maximum of simultaneous queries. Without one, the limit
    /// is the number of worker processes (LIM-9.1).
    pub sources: BTreeMap<String, Option<NonZeroU64>>,
    /// The circuit breakers.
    pub circuit: CircuitSettings,
    /// The memory the replica declares (LIM-2.6).
    pub memory: MemoryBudget,
}

impl LimitsSettings {
    /// The settings of `lane`, if it has worker processes.
    #[must_use]
    pub fn lane(&self, lane: &str) -> Option<&LaneSettings> {
        let mut lanes = self.lanes.iter();
        let found = lanes.find(|(name, _)| name.as_str() == lane);
        found.map(|(_, settings)| settings)
    }
}

/// The memory that `lanes`, `reserve_bytes` for the main process and `cache_bytes` for the cache
/// take, against `budget_bytes` (LIM-2.6).
#[must_use]
pub fn declared_memory(
    lanes: &[(Lane, LaneSettings)],
    reserve_bytes: u64,
    cache_bytes: u64,
    budget_bytes: Option<u64>,
) -> MemoryBudget {
    let of_lanes = lanes.iter().fold(0_u64, |sum, (_, lane)| {
        let process = lane.limits.worker_memory.bytes();
        sum.saturating_add(process.saturating_mul(lane.workers.get()))
    });
    MemoryBudget {
        declared_bytes: of_lanes
            .saturating_add(reserve_bytes)
            .saturating_add(cache_bytes),
        budget_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{WIDE, settings};

    #[test]
    fn lim_2_6_the_declared_memory_adds_every_process_the_reserve_and_the_cache() {
        let lanes = settings(&[("screen", WIDE), ("agents", WIDE)], 3).lanes;
        let memory = declared_memory(&lanes, 5, 7, Some(1));
        assert_eq!(memory.declared_bytes, (6 << 30) + 12);
        assert!(memory.is_exceeded());
        assert!(!declared_memory(&lanes, 0, 0, Some(6 << 30)).is_exceeded());
        assert!(!declared_memory(&lanes, u64::MAX, 1, None).is_exceeded());
    }

    #[test]
    fn lim_2_3_a_lane_is_found_by_its_whole_name_and_has_its_own_limits() {
        let narrow = LaneLimits {
            max_rows: 7,
            ..WIDE
        };
        let settings = settings(&[("screen", WIDE), ("agents", narrow)], 1);
        let rows = |lane| settings.lane(lane).map(|lane| lane.limits.max_rows);
        assert_eq!(rows("screen"), Some(WIDE.max_rows));
        assert_eq!(rows("agents"), Some(7));
        assert_eq!((rows("agent"), rows("Screen")), (None, None));
    }

    #[test]
    fn lim_4_6_an_override_never_shows_its_subject() {
        let declared = LimitOverride {
            issuer: IssuerId::new("partners".to_owned()).unwrap(),
            subject: Some("7c1f".to_owned()),
            lane: None,
            requests_per_minute: Some(NonZeroU64::MIN),
            concurrent_requests: None,
            daily_quota_seconds: None,
        };
        assert!(!format!("{declared:?}").contains("7c1f"));
    }
}
