//! What the limits component reports as it happens, for the metrics (OPS-5.4), the audit log and
//! the alarms (LIM-9.6), and what an operator reads of it (LIM-11.4a).

use std::time::Duration;

use crate::{AlarmChange, Lane};

/// A circuit breaker that opened or closed (LIM-9.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircuitChange {
    /// The source, by its name in the configuration or in the plan (LIM-9.1a).
    pub source: String,
    /// Whether it opened; it closed otherwise.
    pub opened: bool,
    /// What happens to the alarm `source_circuit_open`: it opens with the first circuit breaker
    /// of the replica that opens and closes when none is left open.
    pub alarm: Option<AlarmChange>,
}

/// Who is told what happens in the lanes. Every method returns at once and none can fail: a
/// report never holds back a request (OPS-5.5, LIM-9.6).
pub trait LimitsMonitor: Send + Sync {
    /// `busy` worker processes of `lane` run a query and `queued` requests wait.
    fn occupancy(&self, lane: &Lane, busy: u64, queued: u64);

    /// A request left the queue of `lane` after `wait`, or needed no wait.
    fn waited(&self, lane: &Lane, wait: Duration);

    /// A circuit breaker opened or closed.
    fn circuit(&self, change: &CircuitChange);

    /// The circuit breaker of the declared source `source` starts closed.
    fn declared(&self, source: &str);
}

/// The state of the lanes, the memory and the circuit breakers of a replica (LIM-11.4a). It names
/// no user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LimitsStatus {
    /// Each lane that has processes, in the order of LIM-2.1.
    pub lanes: Vec<LaneStatus>,
    /// The memory of the replica (LIM-2.6).
    pub memory: MemoryBudget,
    /// Each source, by name.
    pub circuit_breakers: Vec<CircuitStatus>,
}

/// The state of one lane (LIM-11.4a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneStatus {
    /// The lane.
    pub lane: Lane,
    /// Its worker processes.
    pub workers: u64,
    /// Those that run a query.
    pub busy: u64,
    /// The requests that wait in its queue.
    pub queued: u64,
    /// The maximum of requests in its queue.
    pub queue_length: u64,
    /// The requests in progress, queued or executing (LIM-4.3).
    pub in_progress: u64,
}

/// The memory a replica declares (LIM-2.6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryBudget {
    /// The worker processes, the reserve of the main process and the memory of the cache.
    pub declared_bytes: u64,
    /// `total_memory_budget`, when it is declared.
    pub budget_bytes: Option<u64>,
}

impl MemoryBudget {
    /// Whether the memory declared does not fit in the budget; never without a budget.
    #[must_use]
    pub fn is_exceeded(&self) -> bool {
        let budget = self.budget_bytes;
        budget.is_some_and(|budget| self.declared_bytes > budget)
    }
}

/// The state of the circuit breaker of one source (LIM-11.4a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircuitStatus {
    /// The source.
    pub source: String,
    /// The seconds until the next probe, rounded up and never below 1, when it is open.
    pub retry_after_seconds: Option<u64>,
}

impl CircuitStatus {
    /// Whether the circuit breaker is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.retry_after_seconds.is_some()
    }
}

/// Reads the state of the lanes of this replica, for an operator (LIM-11.4).
pub trait LimitsReading: Send + Sync {
    /// The state now.
    fn status(&self) -> LimitsStatus;
}
