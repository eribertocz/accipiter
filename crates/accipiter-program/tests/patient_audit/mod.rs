//! The audit log of the replicas that a test wires by hand: the real one, whose requests wait for
//! their record as long as the configuration allows (AUD-6.6).
//!
//! With the 2 seconds of the default, a disk that takes 3 to confirm a write makes a request
//! answer `ACC_AUD_UNAVAILABLE` (AUD-1.2), as it must, and fails a test that proves something
//! else. The default itself is proved with a simulated clock by the tests of `accipiter-audit`.

use accipiter_audit::{AuditLog, CONFIRM_TIMEOUT_MS, GroupCommit, Sealing};
use accipiter_ports::{Clock, ObjectStore};

/// The audit log over `store` with the default groups and the longest `audit.confirm_timeout_ms`.
pub fn patient_audit<S, C>(store: S, clock: C, sealing: Sealing) -> AuditLog<S, C>
where
    S: ObjectStore + 'static,
    C: Clock + 'static,
{
    let default = GroupCommit::default();
    let settings = GroupCommit::new(
        u64::try_from(default.delay().as_millis()).unwrap(),
        u64::try_from(default.max_records().get()).unwrap(),
        *CONFIRM_TIMEOUT_MS.end(),
    )
    .unwrap();
    let wait = accipiter_audit::SystemWait::new();
    AuditLog::with_group_commit(store, clock, wait, sealing, settings).unwrap()
}
