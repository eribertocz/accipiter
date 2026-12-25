//! The daily quota that this replica shares with the others over the work place (LIM-4.4a): what
//! was consumed today is read before the replica is ready, and a background task then writes and
//! reads, so that no request does.

use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::AuditLog;
use accipiter_core::Clock;
use accipiter_limits::{DailyQuota, QuotaSharing};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::places::{Place, Places, WorkPlace};
use tokio::time::{sleep, timeout};

use super::clock::ReplicaClock;
use super::limits::SharedLimits;
use crate::configuration::StartupSettings;
use crate::process_log::{LineLevel, ProcessLog};

/// How often the counts are written and read (LIM-4.4a).
const SHARE_INTERVAL: Duration = Duration::from_secs(30);

/// How long the start waits for a work place that does not answer: it then goes on with the local
/// count (LIM-4.4a, LIM-4.5).
const START: Duration = Duration::from_secs(5);

/// The daily quota of a replica over its work place.
pub type ReplicaQuota = QuotaSharing<&'static WorkPlace>;

/// The daily quota of the replica that writes `audit`, whose chain names its start, for the days
/// of the business time zone of `startup`, with each user as its digest of `owner_key`
/// (OPS-2.14): what the limits ask, and what shares it. It is shared in the background until the runtime stops.
pub(super) async fn start_quota(
    places: &'static Places,
    clock: &Arc<dyn Clock>,
    audit: &AuditLog<&'static Place, ReplicaClock>,
    owner_key: &OwnerDigestKey,
    startup: &StartupSettings,
) -> (SharedLimits, Arc<ReplicaQuota>) {
    let digests = Arc::new(owner_key.clone());
    let lines = ProcessLog::new(Arc::clone(clock));
    let quota = Arc::new(DailyQuota::new(
        &startup.business_time_zone,
        digests,
        Arc::clone(clock),
        Arc::new(move |warning: &str| lines.error_stream(LineLevel::Warn, warning)),
    ));
    let replica = audit.chain_id().to_string();
    let sharing = QuotaSharing::new(places.work(), Arc::clone(&quota), replica);
    let sharing = Arc::new(sharing);
    let _ = timeout(START, sharing.advance()).await;
    let running = Arc::clone(&sharing);
    drop(tokio::spawn(async move {
        loop {
            sleep(SHARE_INTERVAL).await;
            running.advance().await;
        }
    }));
    let shared = SharedLimits {
        replicas: startup.expected_replicas,
        quota,
    };
    (shared, sharing)
}

#[cfg(test)]
pub(super) mod doubles;
