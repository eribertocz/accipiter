//! Where the audit component reports the alarms of reading and expiry (ADM-6.3, OPS-5.7):
//! `audit_integrity_broken` (AUD-8.3a) and `audit_expiry_failed` (AUD-9.9).
//!
//! The component emits nothing itself: the program turns each report into the alarm, and the
//! tests keep the reports.

/// What learns the alarms of reading and expiry.
pub trait AuditMonitor: Send + Sync {
    /// A verification answered `broken` (AUD-8.3a).
    fn integrity_broken(&self);

    /// The alarm `audit_expiry_failed` opens: a day has waited more than 24 hours since it
    /// expired and its work has not ended, or expiry cannot delete (AUD-9.9).
    fn expiry_failed(&self);

    /// The alarm `audit_expiry_failed` closes: the work of every such day ended (AUD-9.9).
    fn expiry_recovered(&self);
}
