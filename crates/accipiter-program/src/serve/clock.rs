//! The clock of a replica, and its check at start-up: the alarm `clock_skew` for each issuer whose discovery response
//! carries a `Date` further from the clock of the replica than its tolerance (OPS-1.4, decision
//! 0084). The start-up never stops for a difference; it stops when the HTTPS client of the
//! issuers cannot be built, for example when the file of the operator's authorities is not
//! valid (IDN-2.4a).

use std::sync::Arc;

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_core::{Clock, SystemClock, UtcTimestamp};
use accipiter_identity::{ClockSkew, HyperTransport, IdentitySettings, clock_skews};

use accipiter_ports::MonotonicInstant;

use super::ServeFailure;

/// The one clock every component of a replica reads (ENG-4.2). The program always gives it the
/// system clock; only a test gives another.
#[derive(Clone)]
pub struct ReplicaClock(Arc<dyn Clock>);

impl ReplicaClock {
    /// The clock of the program: that of the system.
    pub fn system() -> Self {
        Self(Arc::new(SystemClock::new()))
    }

    /// The clock `clock`, for a test.
    #[cfg(test)]
    pub fn of(clock: Arc<dyn Clock>) -> Self {
        Self(clock)
    }

    /// The same clock, shared.
    pub fn shared(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.0)
    }
}

impl std::fmt::Debug for ReplicaClock {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReplicaClock")
            .finish_non_exhaustive()
    }
}

impl Clock for ReplicaClock {
    fn now_utc(&self) -> UtcTimestamp {
        self.0.now_utc()
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.0.now_monotonic()
    }
}

/// The alarm of OPS-1.4 (OPS-5.7).
const CLOCK_SKEW: &str = "clock_skew";

/// Compares `clock` with each issuer of `identity`, on a thread that may block, and raises
/// the alarm for each one beyond its tolerance.
///
/// # Errors
///
/// [`ServeFailure::TrustBundleInvalid`] when the file of `identity.tls_trust_bundle` is not
/// valid, and [`ServeFailure::CertificateAuthorities`] when the authorities of the platform
/// cannot be read.
pub async fn check(identity: &IdentitySettings, clock: ReplicaClock) -> Result<(), ServeFailure> {
    let mode = identity.installation_transport();
    let transport = HyperTransport::new(mode, identity.tls_trust_bundle())?;
    let settings = identity.clone();
    let skews = tokio::task::spawn_blocking(move || clock_skews(&settings, &transport, &clock))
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
