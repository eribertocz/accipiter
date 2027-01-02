//! The limits of the test door.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use accipiter_core::Lane;
use accipiter_core::interfaces::{
    AskedTurn, ByteSize, CircuitStatus, ConcurrencySlot, Consumption, ExecutionLimits,
    ExecutionTurn, LaneStatus, LimitRejection, LimitedUser, LimitsReading, LimitsStatus,
    MemoryBudget, PlanLimits, RequestLimits, UserLimits, UserStanding,
};

/// Limits that admit everything but more simultaneous requests than a test sets, with generous
/// execution limits.
pub struct OpenLimits {
    /// The most simultaneous requests, all of one user.
    pub simultaneous: AtomicUsize,
    /// Those counted now, and one more.
    counted: Arc<()>,
}

impl Default for OpenLimits {
    fn default() -> Self {
        Self {
            simultaneous: AtomicUsize::new(usize::MAX),
            counted: Arc::default(),
        }
    }
}

impl OpenLimits {
    /// The simultaneous requests counted now.
    pub fn counted(&self) -> usize {
        Arc::strong_count(&self.counted) - 1
    }
}

/// One lane that is full, a budget, and two sources, one with its circuit breaker open.
impl LimitsReading for OpenLimits {
    fn status(&self) -> LimitsStatus {
        let circuit = |source: &str, retry_after_seconds| CircuitStatus {
            source: source.to_owned(),
            retry_after_seconds,
        };
        LimitsStatus {
            lanes: vec![LaneStatus {
                lane: Lane::new("screen".to_owned()),
                workers: 6,
                busy: 6,
                queued: 2,
                queue_length: 60,
                in_progress: 8,
            }],
            memory: MemoryBudget {
                declared_bytes: 32_212_254_720,
                budget_bytes: Some(51_539_607_552),
            },
            circuit_breakers: vec![circuit("gold", None), circuit("silver", Some(7))],
        }
    }
}

impl RequestLimits for OpenLimits {
    fn admit_rate(&self, _user: &LimitedUser) -> Result<(), LimitRejection> {
        Ok(())
    }

    fn admit_lists(&self, _user: &LimitedUser, _lists: usize) -> Result<(), LimitRejection> {
        Ok(())
    }

    fn admit_concurrent(&self, _user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection> {
        if self.counted() >= self.simultaneous.load(Ordering::SeqCst) {
            return Err(LimitRejection::Concurrency);
        }
        let counted = Arc::clone(&self.counted);
        Ok(ConcurrencySlot::new(Box::new(move || drop(counted))))
    }

    fn free_slot(&self, user: &LimitedUser) -> Option<ConcurrencySlot> {
        self.admit_concurrent(user).ok()
    }

    fn admit_quota(&self, _user: &LimitedUser) -> Result<(), LimitRejection> {
        Ok(())
    }

    fn standing(&self, _user: &LimitedUser) -> UserStanding {
        UserStanding {
            limits: UserLimits {
                requests_per_minute: NonZeroU64::MAX,
                concurrent_requests: NonZeroU64::MAX,
                daily_quota_seconds: None,
            },
            consumption: Consumption {
                requests_last_minute: 0,
                concurrent_requests: 0,
                quota_seconds_used: None,
            },
        }
    }

    fn execution_limits(&self, _user: &LimitedUser, _plan: PlanLimits) -> ExecutionLimits {
        ExecutionLimits::new(
            Duration::from_secs(60),
            u64::MAX,
            ByteSize::new(1 << 40),
            ByteSize::new(1 << 30),
            ByteSize::new(1 << 30),
        )
    }

    fn ask_turn(
        &self,
        _user: &LimitedUser,
        _sources: &BTreeSet<String>,
    ) -> Result<AskedTurn, LimitRejection> {
        Ok(AskedTurn::Now(ExecutionTurn::new(Box::new(|_answer| {}))))
    }
}
