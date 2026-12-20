//! The clock check of start-up: the alarm `clock_skew` for each issuer whose discovery response
//! carries a `Date` further from the clock of the replica than its tolerance (OPS-1.4, decision
//! 0084). The start-up never stops for a difference; it stops when the HTTPS client of the
//! issuers cannot be built, for example when the file of the operator's authorities is not
//! valid (IDN-2.4a).

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_core::SystemClock;
use accipiter_identity::{ClockSkew, HyperTransport, IdentitySettings, clock_skews};

use super::ServeFailure;

/// The alarm of OPS-1.4 (OPS-5.7).
const CLOCK_SKEW: &str = "clock_skew";

/// Compares the clock with each issuer of `identity`, on a thread that may block, and raises
/// the alarm for each one beyond its tolerance.
///
/// # Errors
///
/// [`ServeFailure::TrustBundleInvalid`] when the file of `identity.tls_trust_bundle` is not
/// valid, and [`ServeFailure::CertificateAuthorities`] when the authorities of the platform
/// cannot be read.
pub async fn check(identity: &IdentitySettings) -> Result<(), ServeFailure> {
    let mode = identity.development_mode();
    let transport = HyperTransport::new(mode, identity.tls_trust_bundle())?;
    let settings = identity.clone();
    let skews = tokio::task::spawn_blocking(move || {
        clock_skews(&settings, &transport, &SystemClock::new())
    })
    .await
    .unwrap_or_default();
    skews.iter().for_each(raise);
    Ok(())
}

/// Records the alarm `clock_skew` for `skew`: the metric `accipiter_alarms_total` with the
/// label `type`, and a technical event that names the issuer and the difference (OPS-5.7).
pub fn raise(skew: &ClockSkew) {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = CLOCK_SKEW,
        value = 1_u64
    );
    tracing::warn!(
        alarm = CLOCK_SKEW,
        issuer = skew.issuer_id.as_str(),
        difference_seconds = skew.difference_seconds
    );
}
