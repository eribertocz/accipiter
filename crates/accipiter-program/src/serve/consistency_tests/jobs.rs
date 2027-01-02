//! The jobs of two replicas over one work place (JOB-2.2, JOB-2.3a): no job runs twice, none is
//! lost when a replica is killed, one that was frozen stores nothing when it goes on, and
//! whoever reads the work place learns nothing (JOB-1.4a).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::job::Job;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::{Collecting, JobTimes, ResultItem};
use accipiter_ports::{Identity, ObjectStore, Scope};
use accipiter_storage::places::ObjectKey;

use super::super::jobs::Kept;
use super::freezing::Freezing;
use super::observe::{analyst, question, statuses};
use super::replica::Replica;
use super::run::{Kind, Run};
use super::{P1, P2, one_at_a_time};

/// How many jobs the two replicas share out.
const JOBS: usize = 6;

/// How long a case waits for a state, in looks of 20 milliseconds.
const LOOKS: usize = 1_500;

/// The analyst, who may use the jobs.
fn creator() -> Identity {
    let scopes = BTreeSet::from([Scope::Query, Scope::Background]);
    Identity {
        scopes,
        ..analyst()
    }
}

/// Makes the replica of `kept` look at the queue often, and share the work place with another.
pub(super) fn hurry(kept: &mut Kept) {
    let jobs = kept.jobs.as_mut().unwrap();
    jobs.settings.one_replica = false;
    jobs.settings.times = JobTimes {
        look: Duration::from_millis(20),
        renew: Duration::from_millis(50),
        ..JobTimes::default()
    };
}

/// The job that the question of the cases creates on `replica`.
async fn create(replica: &Replica) -> RequestId {
    let body = question(None);
    let request = check_request(body.as_bytes(), RequestSizeLimit::DEFAULT).unwrap();
    let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
    let caller = creator();
    let created = replica.path.create_job(&received, &caller, &request);
    let job = created.await.unwrap();
    RequestId::parse(job.job_id.as_str()).unwrap()
}

/// The document of `job_id` that `replica` answers.
async fn document(replica: &Replica, job_id: RequestId) -> Job {
    let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
    let requested = job_id.to_string();
    let caller = creator();
    let status = replica
        .path
        .job_status(&received, &caller, &requested, None);
    status.await.unwrap()
}

/// The name of the state of `job_id` that `replica` answers.
async fn state(replica: &Replica, job_id: RequestId) -> String {
    let state = serde_json::to_value(document(replica, job_id).await.state).unwrap();
    state.as_str().unwrap().to_owned()
}

/// Waits until `replica` answers that `job_id` is `expected`.
pub(super) async fn until(replica: &Replica, job_id: RequestId, expected: &str) {
    for _ in 0..LOOKS {
        if state(replica, job_id).await == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "it is not {expected}: {:?}",
        document(replica, job_id).await
    );
}

/// The publications that the rows of the result of `job_id` name, as `replica` collects it.
async fn collected(replica: &Replica, job_id: RequestId) -> Vec<String> {
    let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
    let requested = job_id.to_string();
    let caller = creator();
    let result = replica
        .path
        .collect(&received, &caller, (&requested, Collecting::Job), |_| true);
    let (_, mut stream) = result.await.unwrap();
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item);
    }
    assert!(matches!(items.last(), Some(ResultItem::Receipt(_))));
    statuses(&items)
}

/// The objects of `job_id` in the work place of `replica`, by their keys.
async fn objects(replica: &Replica, job_id: RequestId) -> Vec<(String, Vec<u8>)> {
    let (work, job_id) = (replica.places.work(), job_id.to_string());
    let prefix = ObjectKey::new("jobs").unwrap();
    let mut objects = Vec::new();
    for entry in ObjectStore::list(work, Some(&prefix)).await.unwrap() {
        let key = entry.key.as_str();
        if key.contains(&job_id) {
            let stored = ObjectStore::read(work, &entry.key).await.unwrap();
            objects.push((key.to_owned(), stored.unwrap().bytes));
        }
    }
    objects
}

/// A run whose replicas offer jobs, with the conformance model active over `P1`.
fn run_with_jobs(run: Option<Run>) -> Option<Run> {
    let run = run?.with_jobs();
    run.publish(P1, Kind::Valid);
    run.activate_model(P1);
    Some(run)
}

/// A new run on the object store, and one on local disk.
pub(super) fn on_the_server(name: &str) -> Option<Run> {
    run_with_jobs(Run::new(name, &[P1, P2]))
}

pub(super) fn on_disk(name: &str) -> Option<Run> {
    run_with_jobs(Run::on_disk(name, &[P1, P2]))
}

/// Jobs created on the first replica of `names` run once each, in any, and each replica gives
/// every result.
fn no_job_runs_twice(run: &Run, names: &[&str]) {
    let replicas: Vec<_> = names
        .iter()
        .map(|name| run.replica_with(name, hurry))
        .collect();
    let last = replicas.last().unwrap();
    run.runtime.block_on(async {
        let mut created = Vec::new();
        for _ in 0..JOBS {
            created.push(create(&replicas[0]).await);
        }
        for replica in &replicas {
            replica.path.start_jobs();
        }
        let mut runs = Vec::new();
        for job_id in created {
            until(last, job_id, "succeeded").await;
            for replica in &replicas {
                let rows = collected(replica, job_id).await;
                assert!(!rows.is_empty() && rows.iter().all(|row| row == P1));
            }
            let mut started = 0;
            for replica in &replicas {
                started += replica.starts(job_id).await;
            }
            runs.push(started);
        }
        assert_eq!(runs, [1; JOBS]);
    });
}

/// The replica `name`, which freezes while it stores its first result, and its store.
fn freezing(run: &Run, name: &str) -> (Replica, Arc<Freezing>) {
    let mut store = None;
    let replica = run.replica_with(name, |kept| {
        hurry(kept);
        let jobs = kept.jobs.as_mut().unwrap();
        let freezing = Arc::new(Freezing::new(Arc::clone(&jobs.store)));
        jobs.store = Arc::clone(&freezing) as _;
        store = Some(freezing);
    });
    (replica, store.unwrap())
}

/// A replica freezes alone for longer than it may go without renewing: when it goes on it leaves
/// its run, of which nothing stays, and the job runs once more.
fn a_replica_that_froze_alone_runs_its_job_again(run: &Run) {
    let (replica, store) = freezing(run, "alone");
    run.runtime.block_on(async {
        let job_id = create(&replica).await;
        replica.path.start_jobs();
        store.froze().await;
        replica.clock.advance(Duration::from_secs(80));
        store.thaw();
        until(&replica, job_id, "succeeded").await;
        assert_eq!(replica.starts(job_id).await, 2);
        let rows = collected(&replica, job_id).await;
        assert!(!rows.is_empty() && rows.iter().all(|row| row == P1));
        let first_run = format!("jobs/result/{job_id}/1/");
        let stored = objects(&replica, job_id).await;
        assert!(stored.iter().all(|(key, _)| !key.starts_with(&first_run)));
    });
}

/// A replica freezes while it stores its result; the other takes its job back once and ends it.
/// With `thaws`, the first goes on then, and stores nothing.
fn a_frozen_replica_loses_its_job(run: &Run, thaws: bool) {
    let (first, store) = freezing(run, "first");
    let second = run.replica_with("second", hurry);
    run.runtime.block_on(async {
        let job_id = create(&first).await;
        first.path.start_jobs();
        store.froze().await;
        second.path.start_jobs();
        until(&second, job_id, "running").await;
        // It sees the same state for less than a minute, and then for more (JOB-2.3a).
        second.clock.advance(Duration::from_secs(40));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(state(&second, job_id).await, "running");
        assert_eq!(second.starts(job_id).await, 0);
        second.clock.advance(Duration::from_secs(40));
        until(&second, job_id, "succeeded").await;
        let stored = objects(&second, job_id).await;
        if thaws {
            first.clock.advance(Duration::from_secs(80));
            store.thaw();
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(objects(&second, job_id).await, stored);
        }
        assert_ne!(stored, [], "the result is stored");
        let rows = collected(&second, job_id).await;
        assert!(!rows.is_empty() && rows.iter().all(|row| row == P1));
        assert_eq!(second.starts(job_id).await, 1);
    });
}

/// What the work place holds of a stored result says neither who asked, nor what, nor a value.
fn nothing_is_readable(run: &Run) {
    let replica = run.replica_with("replica", hurry);
    run.runtime.block_on(async {
        let job_id = create(&replica).await;
        replica.path.start_jobs();
        until(&replica, job_id, "succeeded").await;
        let objects = objects(&replica, job_id).await;
        assert!(objects.len() >= 3, "what it asks, its state and its result");
        let identity = analyst();
        let told = [
            identity.subject.as_str(),
            identity.issuer_id.as_str(),
            "analyst",
            "total_amount",
            "orders",
            P1,
        ];
        for (key, bytes) in objects {
            for told in told {
                let is_told = bytes
                    .windows(told.len())
                    .any(|part| part == told.as_bytes());
                assert!(!is_told && !key.contains(told), "{key} says {told}");
            }
        }
    });
}

// Covers: behavior/jobs/background.md#17
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn job_2_2_two_replicas_on_the_object_store_run_no_job_twice() {
    let _turn = one_at_a_time();
    if let Some(run) = on_the_server("jobs-once") {
        no_job_runs_twice(&run, &["first", "second"]);
    }
}

// Covers: behavior/jobs/background.md#6
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn job_2_3_the_job_of_a_killed_replica_runs_once_in_the_other() {
    let _turn = one_at_a_time();
    if let Some(run) = on_the_server("jobs-killed") {
        a_frozen_replica_loses_its_job(&run, false);
    }
}

// Covers: behavior/jobs/background.md#19
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn job_2_3a_a_frozen_replica_that_goes_on_stores_nothing() {
    let _turn = one_at_a_time();
    if let Some(run) = on_the_server("jobs-frozen") {
        a_frozen_replica_loses_its_job(&run, true);
    }
}

// Covers: behavior/jobs/background.md#23
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage`"]
fn job_1_4a_the_object_store_tells_nothing_of_a_job() {
    let _turn = one_at_a_time();
    if let Some(run) = on_the_server("jobs-sealed") {
        nothing_is_readable(&run);
    }
}

#[test]
fn job_1_4a_the_local_disk_tells_nothing_of_a_job() {
    if let Some(run) = on_disk("jobs-sealed-disk") {
        nothing_is_readable(&run);
    }
}

#[test]
fn job_2_2_a_replica_on_local_disk_runs_each_job_once() {
    if let Some(run) = on_disk("jobs-once-disk") {
        no_job_runs_twice(&run, &["only"]);
    }
}

#[test]
fn job_2_3a_a_replica_that_froze_alone_runs_its_job_again() {
    if let Some(run) = on_disk("jobs-frozen-disk") {
        a_replica_that_froze_alone_runs_its_job_again(&run);
    }
}
