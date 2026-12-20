//! The alarm `audit_forward_failed` (AUD-8.9, OPS-5.7): it opens after forwarding has gone
//! [`ALARM_AFTER`] without an accepted batch, and closes when a batch is accepted again.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::MonotonicInstant;

use super::settings::ALARM_AFTER;

/// The type of the alarm (AUD-8.9).
pub const FORWARD_FAILED_ALARM: &str = "audit_forward_failed";

/// Whether the alarm of forwarding is open, as the rest of the program reads it.
#[derive(Debug, Clone, Default)]
pub struct ForwardStatus {
    open: Arc<AtomicBool>,
}

impl ForwardStatus {
    /// Whether the alarm `audit_forward_failed` is open.
    #[must_use]
    pub fn alarm_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }
}

/// The alarm and the instant since which no batch was accepted.
#[derive(Debug, Default)]
pub(crate) struct ForwardAlarm {
    status: ForwardStatus,
    failing_since: Option<MonotonicInstant>,
}

impl ForwardAlarm {
    /// The status the alarm reports to.
    pub(crate) fn status(&self) -> ForwardStatus {
        self.status.clone()
    }

    /// A batch was accepted: the failure ends, and an open alarm closes.
    pub(crate) fn accepted(&mut self) {
        self.failing_since = None;
        self.status.open.store(false, Ordering::Release);
    }

    /// A round failed at `now`. The alarm opens, once, when no batch was accepted for
    /// [`ALARM_AFTER`] since the first failure; it is counted on `accipiter_alarms_total`
    /// (OPS-5.7).
    pub(crate) fn failed(&mut self, now: MonotonicInstant) {
        let since = *self.failing_since.get_or_insert(now);
        if now.duration_since(since) >= ALARM_AFTER
            && !self.status.open.swap(true, Ordering::AcqRel)
        {
            tracing::info!(
                target: METRIC_TARGET,
                metric = "accipiter_alarms_total",
                "type" = FORWARD_FAILED_ALARM,
                value = 1_u64
            );
        }
    }
}
