//! The clock check of start-up: the alarm `clock_skew` for each issuer whose discovery response
//! carries a `Date` further from the clock of the replica than its tolerance (OPS-1.4, decision
//! 0084). The start-up never stops for it.

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_core::SystemClock;
use accipiter_identity::{ClockSkew, HyperTransport, IdentitySettings, clock_skews};

/// The alarm of OPS-1.4 (OPS-5.7).
const CLOCK_SKEW: &str = "clock_skew";

/// Compares the clock with each issuer of `identity`, on a thread that may block, and raises
/// the alarm for each one beyond its tolerance.
pub async fn check(identity: &IdentitySettings) {
    let Ok(transport) = HyperTransport::new(identity.development_mode()) else {
        return;
    };
    let settings = identity.clone();
    let skews = tokio::task::spawn_blocking(move || {
        clock_skews(&settings, &transport, &SystemClock::new())
    })
    .await
    .unwrap_or_default();
    skews.iter().for_each(raise);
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
