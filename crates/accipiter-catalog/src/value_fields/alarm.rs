//! The alarm `value_search_field_excluded` (DIS-9.2a, OPS-5.7): it opens for each declared field
//! that is left out and closes when the field is searchable again.

use std::collections::BTreeSet;
use std::sync::Mutex;

use accipiter_contracts::codes::AlarmCode;
use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{AlarmChange, AlarmEvent, AuditEvent, AuditTrail};

use super::held;

/// The code of the alarm.
const CODE: AlarmCode = AlarmCode::DisValueSearchFieldExcluded;

/// The fields whose alarm is open.
#[derive(Debug, Default)]
pub(super) struct ExcludedAlarm(Mutex<BTreeSet<String>>);

impl ExcludedAlarm {
    /// Opens the alarm of each field of `excluded` that has none open, and closes those of the
    /// other fields, each recorded in `audit`. A change that the audit log does not confirm is
    /// tried again at the next call.
    pub(super) async fn follow(&self, excluded: &BTreeSet<String>, audit: &dyn AuditTrail) {
        let open = held(&self.0).clone();
        for reference in excluded.difference(&open) {
            if recorded(audit, AlarmChange::Opened).await {
                announce(reference);
                held(&self.0).insert(reference.clone());
            }
        }
        for reference in open.difference(excluded) {
            if recorded(audit, AlarmChange::Closed).await {
                held(&self.0).remove(reference);
            }
        }
    }
}

/// Records `change` in `audit`; whether it was confirmed.
async fn recorded(audit: &dyn AuditTrail, change: AlarmChange) -> bool {
    let alarm_type = CODE.alarm_type();
    let event = AuditEvent::Alarm(AlarmEvent { alarm_type, change });
    audit.record(&event).await.is_ok()
}

/// Counts the alarm that opened, and says in the technical log which field it is of: the record
/// and the metric hold no detail (OPS-5.7).
fn announce(reference: &str) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = CODE.alarm_type(),
        value = 1_u64
    );
    tracing::warn!(
        code = CODE.text(),
        "type" = CODE.alarm_type(),
        reason = reference
    );
}
