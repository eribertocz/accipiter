//! The usage of the metrics and fields that this replica counts, over the work place (DIS-4.4a):
//! the background task that writes the days and adds them up, so that no request does.

use std::sync::Arc;
use std::time::Duration;

use accipiter_catalog::Usage;
use accipiter_core::Clock;
use accipiter_storage::places::{Places, WorkPlace};

/// How often the background task asks whether something is due. What is due is decided with the
/// injected clock (ENG-4.2).
const WAKE_INTERVAL: Duration = Duration::from_secs(10);

/// The usage a replica counts.
pub type ReplicaUsage = Usage<&'static WorkPlace>;

/// The usage of the replica whose start is `replica`, which writes and adds up its days in the
/// background until the runtime stops.
pub(super) fn start_usage(
    places: &'static Places,
    clock: Arc<dyn Clock>,
    replica: String,
) -> Arc<ReplicaUsage> {
    let usage = Arc::new(Usage::new(places.work(), clock, replica));
    let running = Arc::clone(&usage);
    drop(tokio::spawn(async move {
        loop {
            running.advance().await;
            tokio::time::sleep(WAKE_INTERVAL).await;
        }
    }));
    usage
}
