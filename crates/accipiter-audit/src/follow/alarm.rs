//! The alarms of what follows a seal (OPS-5.7): `seal_copy_failed` (OPS-2.12) and
//! `seal_timestamp_failed` (AUD-7.8). Each opens when a round fails and closes when a round
//! succeeds; each change is recorded in the audit log, and each opening is counted on
//! `accipiter_alarms_total`. The record and the metric carry only the type.

use accipiter_contracts::telemetry::METRIC_TARGET;

/// The type of the alarm of a failed copy (OPS-2.12).
pub const SEAL_COPY_FAILED_ALARM: &str = "seal_copy_failed";

/// The type of the alarm of a missing time stamp (AUD-7.8).
pub const SEAL_TIMESTAMP_FAILED_ALARM: &str = "seal_timestamp_failed";

/// One alarm and whether it is open.
#[derive(Debug)]
pub(super) struct FollowAlarm {
    kind: &'static str,
    open: bool,
}

impl FollowAlarm {
    /// The alarm of type `kind`, closed.
    pub(super) const fn new(kind: &'static str) -> Self {
        Self { kind, open: false }
    }

    /// The type of the alarm.
    pub(super) const fn kind(&self) -> &'static str {
        self.kind
    }

    /// Whether it is open.
    pub(super) const fn is_open(&self) -> bool {
        self.open
    }

    /// Notes the outcome of a round, `succeeded` or not. Answers the change, `Some(true)` when
    /// it opens and `Some(false)` when it closes; an opening is counted (OPS-5.7).
    pub(super) fn report(&mut self, succeeded: bool) -> Option<bool> {
        if succeeded != self.open {
            return None;
        }
        self.open = !succeeded;
        if self.open {
            tracing::info!(
                target: METRIC_TARGET,
                metric = "accipiter_alarms_total",
                "type" = self.kind,
                value = 1_u64
            );
        }
        Some(self.open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_2_12_the_alarm_opens_once_and_closes_on_success() {
        let mut alarm = FollowAlarm::new(SEAL_COPY_FAILED_ALARM);
        assert_eq!(alarm.report(true), None);
        assert_eq!(alarm.report(false), Some(true));
        assert_eq!(alarm.report(false), None);
        assert!(alarm.is_open());
        assert_eq!(alarm.report(true), Some(false));
        assert_eq!(alarm.kind(), "seal_copy_failed");
    }
}
