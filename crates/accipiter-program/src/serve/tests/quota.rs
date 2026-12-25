//! The daily quota at an orderly stop (LIM-4.4a, ADM-10.3).

use accipiter_ports::{ObjectStore as _, TestClock};

use super::super::quota::doubles::{Counting, user};
use super::*;

// Covers: behavior/limits/basic.md#11
#[test]
fn lim_4_4a_an_orderly_stop_writes_what_was_counted_since_the_last_time() {
    let configuration = configuration("quota-stop", UPSTREAM);
    let other = super::configuration("quota-stop-work", UPSTREAM);
    let dispatch = tracing::Dispatch::none();
    runtime(&dispatch).unwrap().block_on(async {
        let secrets = SecretReader::open(other.secrets_directory.as_ref().unwrap()).unwrap();
        let opened = data::open_places(&other.startup, &secrets, &ReplicaClock::system()).await;
        let work = opened.unwrap().work();
        let clock = Arc::new(TestClock::new(SystemClock::new().now_utc()));
        let counting = Counting::new(&other.limits, work, &clock, "stopped");
        let alice = user("alice");
        counting.run(&alice);

        let worker = PathBuf::from("accipiter-worker");
        let publications = Arc::new(Publications::new());
        let started = start_serving(configuration, publications, None, worker).await;
        let mut serving = started.unwrap();
        // The quota of the replica that stops is that of the test, which counted something.
        serving.quota = Arc::clone(&counting.sharing);
        assert_eq!(work.list(None).await.unwrap().len(), 0);
        serving.until(std::future::ready(())).await;

        let next = Counting::new(&other.limits, work, &clock, "next");
        next.sharing.advance().await;
        assert_eq!(next.used(&alice), 1);
    });
}
