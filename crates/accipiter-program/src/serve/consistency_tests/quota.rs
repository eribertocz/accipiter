//! The daily quota of several replicas over one work place (LIM-4.4a, LIM-4.5): no count is lost,
//! also when a replica stops by force between two writes.

use std::sync::Arc;
use std::time::Duration;

use accipiter_limits::LimitsSettings;
use accipiter_ports::{Clock as _, SystemClock, TestClock, UtcDay};
use accipiter_storage::places::{Places, WorkPlace};
use accipiter_storage::secrets::SecretReader;
use tokio::time::timeout;

use super::super::quota::doubles::{Counting, user};
use super::P1;
use super::run::Run;

/// How many times each replica counts and shares.
const ROUNDS: u64 = 12;

/// The work place that the replicas of `run` share, and the lanes of its configuration.
async fn shared(run: &Run) -> (&'static WorkPlace, LimitsSettings) {
    let configuration = run.configuration("quota");
    let directory = configuration.secrets_directory.unwrap();
    let secrets = SecretReader::open(&directory).unwrap();
    let clock = Arc::new(SystemClock::new());
    let places = Places::open(&configuration.startup.storage, &secrets, clock).await;
    let places: &'static Places = Box::leak(Box::new(places.unwrap()));
    (places.work(), configuration.limits)
}

/// Two replicas count at the same time, one of them with writes cut before their answer arrives;
/// then that one stops by force. The other, and one that starts later, know every second.
async fn count_and_stop_by_force(run: &Run) {
    let name = run.environment.as_str();
    let (work, limits) = shared(run).await;
    let today = UtcDay::of(SystemClock::new().now_utc());
    let clock = Arc::new(TestClock::new(today.start()));
    clock.advance(Duration::from_secs(12 * 3_600));
    let start = |replica: &str| Counting::new(&limits, work, &clock, &format!("{name}-{replica}"));
    let (first, second) = (start("first"), start("second"));
    // Each run has a user of its own: the work place may hold the objects of others.
    let ana = user(name);
    for round in 0..ROUNDS {
        first.run(&ana);
        second.run(&ana);
        let sharing = Arc::clone(&second.sharing);
        let advancing = tokio::spawn(async move { sharing.advance().await });
        let _ = timeout(Duration::from_millis(round), first.sharing.write()).await;
        advancing.await.unwrap();
    }
    // The last write that ended before the stop holds every second of the first replica.
    first.sharing.write().await;
    first.run(&ana);
    let cut = first.sharing.write();
    let _ = timeout(Duration::from_micros(1), cut).await;
    drop(first);

    second.sharing.advance().await;
    let third = start("third");
    third.sharing.advance().await;
    let known = [&second, &third].map(|replica| replica.used(&ana));
    let least = 2 * ROUNDS;
    for known in known {
        assert!((least..=least + 1).contains(&known), "{known} of {least}");
    }
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn lim_4_4a_two_replicas_on_the_object_store_never_lose_a_count() {
    let Some(run) = Run::new("quota", &[P1]) else {
        return;
    };
    run.runtime.block_on(count_and_stop_by_force(&run));
}

#[test]
fn lim_4_4a_two_replicas_on_local_disk_never_lose_a_count() {
    let Some(run) = Run::on_disk("quota-disk", &[P1]) else {
        return;
    };
    run.runtime.block_on(count_and_stop_by_force(&run));
}
