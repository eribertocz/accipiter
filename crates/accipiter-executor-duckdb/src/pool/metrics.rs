//! What the worker processes of a lane tell the metrics: how many are alive and each one replaced,
//! with its reason (OPS-5.4), and the alarm of a lost one (OPS-5.7).

use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use accipiter_contracts::telemetry::METRIC_TARGET;

use super::{Slot, WorkerPool};
use crate::process::WorkerProcess;

/// The alarm type of a lost worker process (EXD-1.5, OPS-5.7).
const WORKER_LOST_ALARM: &str = "worker_lost";

/// Why a worker process is replaced: the label `reason` of `accipiter_workers_replaced_total`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Replaced {
    /// It was lost while it ran a query (EXD-1.5).
    Lost,
    /// It did not confirm an interruption within the grace period (EXD-6.3).
    Unresponsive,
    /// Its engine was not healthy after an exhaustion of resources (EXD-6.4).
    Unhealthy,
    /// It reached its queries or its lifetime (EXD-1.7).
    Recycled,
    /// It was prepared for the locations of another publication (EXD-4.8).
    Publication,
}

impl Replaced {
    const fn label(self) -> &'static str {
        match self {
            Self::Lost => "lost",
            Self::Unresponsive => "unresponsive",
            Self::Unhealthy => "unhealthy",
            Self::Recycled => "recycled",
            Self::Publication => "publication",
        }
    }
}

impl WorkerPool {
    /// Counts a process replaced for `reason`; none is once the pool stops, which replaces none.
    pub(super) fn count_replaced(&self, reason: Replaced) {
        if self.stopping.load(Ordering::Acquire) {
            return;
        }
        tracing::info!(
            target: METRIC_TARGET,
            metric = "accipiter_workers_replaced_total",
            lane = self.lane.as_str(),
            reason = reason.label(),
            value = 1_u64
        );
    }

    /// The processes of `slots` that are alive: those that run a query, and the free ones that
    /// have not exited. The gauge is told when their number changes, while `slots` is locked, so
    /// that the last value told is the last one counted.
    pub(super) fn count_alive(&self, slots: &mut [Slot]) -> usize {
        let alive = slots
            .iter_mut()
            .map(|slot| slot.busy || slot.process.as_mut().is_some_and(WorkerProcess::is_running))
            .filter(|alive| *alive)
            .count();
        let mut told = self.alive.lock().unwrap_or_else(PoisonError::into_inner);
        if told.replace(alive) != Some(alive) {
            tracing::info!(
                target: METRIC_TARGET,
                metric = "accipiter_workers_alive",
                lane = self.lane.as_str(),
                value = u64::try_from(alive).unwrap_or(u64::MAX)
            );
        }
        alive
    }
}

/// Records the alarm of a lost process as the metric `accipiter_alarms_total` (OPS-5.7).
pub(super) fn record_alarm() {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = WORKER_LOST_ALARM,
        value = 1_u64
    );
}
