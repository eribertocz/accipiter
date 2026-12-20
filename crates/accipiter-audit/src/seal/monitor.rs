//! Where the audit component reports how late sealing is (AUD-7.4, OPS-5.4, OPS-5.7).
//!
//! The sealer reports through [`SealingMonitor`] and emits nothing itself: the program turns
//! each report into the metric `accipiter_sealing_delay_seconds` and the alarm
//! `audit_seal_delayed`, and the tests keep the reports.

use std::time::Duration;

/// What learns how late sealing is.
pub trait SealingMonitor: Send + Sync {
    /// The time since the last stored seal, after each round of sealing.
    fn sealing_delay(&self, delay: Duration);

    /// The alarm of the seal delay: a round of sealing failed, the first since a seal was
    /// stored (AUD-7.4).
    fn seal_delayed(&self);
}
