//! Opening the declared places at start-up (OPS-2.1 to OPS-2.13).

use std::num::NonZeroU64;

use accipiter_core::SystemRandomness;
use accipiter_storage::places::{
    AuditProtection, ExpectedReplicas, Places, check_single_replica, probe_conditional_writes,
};
use accipiter_storage::secrets::SecretReader;

use super::super::ServeFailure;
use super::super::clock::ReplicaClock;
use crate::configuration::StartupSettings;

/// Opens the places of `startup`, kept for as long as the program runs (OPS-1.2): the check that
/// a local place serves one replica (OPS-2.9), the places with the lock of each local one
/// (OPS-2.1, OPS-2.9), the probe of conditional writes (OPS-2.3), then the start-up log line of
/// the protection of the audit log (OPS-2.13).
///
/// # Errors
///
/// [`ServeFailure::Storage`] with the code of the first check that fails.
pub async fn open_places(
    startup: &StartupSettings,
    secrets: &SecretReader,
    clock: &ReplicaClock,
) -> Result<&'static Places, ServeFailure> {
    let replicas = match startup.expected_replicas {
        Some(NonZeroU64::MIN) => ExpectedReplicas::One,
        _ => ExpectedReplicas::NotOne,
    };
    check_single_replica(&startup.storage, replicas)?;
    let places = Places::open(&startup.storage, secrets, clock.shared()).await?;
    probe_conditional_writes(places.durable(), clock, &SystemRandomness::new()).await?;
    log_audit_protection(AuditProtection::of(&startup.storage));
    Ok(Box::leak(Box::new(places)))
}

/// Writes the start-up log line of the protection of the audit log: its name and what it guards
/// against (OPS-2.13).
pub fn log_audit_protection(protection: AuditProtection) {
    tracing::info!(
        audit_protection = protection.name(),
        "audit log protection {}: {}",
        protection.name(),
        protection.guards_against()
    );
}
