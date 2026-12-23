//! The alarms of the declared fields (DIS-9.2a, DIS-9.3, OPS-5.7): each opens for a field, and
//! closes when its cause ends for that field.

use std::collections::BTreeSet;
use std::sync::Mutex;

use accipiter_contracts::codes::AlarmCode;
use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{AlarmChange, AlarmEvent, AuditEvent, AuditTrail};

use super::held;

/// One alarm, with the fields for which it is open.
#[derive(Debug)]
pub(super) struct FieldAlarm {
    code: AlarmCode,
    open: Mutex<BTreeSet<String>>,
}

impl FieldAlarm {
    /// The alarm of `code`, open for no field.
    pub(super) fn new(code: AlarmCode) -> Self {
        Self {
            code,
            open: Mutex::default(),
        }
    }

    /// Opens the alarm of each field of `fields` that has none open, and closes those of the
    /// other fields, each recorded in `audit`. A change that the audit log does not confirm is
    /// tried again at the next call.
    pub(super) async fn follow(&self, fields: &BTreeSet<String>, audit: &dyn AuditTrail) {
        let open = held(&self.open).clone();
        for reference in fields.difference(&open) {
            if self.recorded(audit, AlarmChange::Opened).await {
                self.announce(reference);
                held(&self.open).insert(reference.clone());
            }
        }
        for reference in open.difference(fields) {
            if self.recorded(audit, AlarmChange::Closed).await {
                held(&self.open).remove(reference);
            }
        }
    }

    /// Records `change` in `audit`; whether it was confirmed.
    async fn recorded(&self, audit: &dyn AuditTrail, change: AlarmChange) -> bool {
        let alarm_type = self.code.alarm_type();
        let event = AuditEvent::Alarm(AlarmEvent { alarm_type, change });
        audit.record(&event).await.is_ok()
    }

    /// Counts the alarm that opened, and says in the technical log which field it is of: the record
    /// and the metric hold no detail (OPS-5.7).
    fn announce(&self, reference: &str) {
        tracing::info!(
            target: METRIC_TARGET,
            metric = "accipiter_alarms_total",
            "type" = self.code.alarm_type(),
            value = 1_u64
        );
        tracing::warn!(
            code = self.code.text(),
            "type" = self.code.alarm_type(),
            reason = reference
        );
    }
}
