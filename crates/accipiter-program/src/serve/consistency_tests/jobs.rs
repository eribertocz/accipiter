//! The jobs of two replicas over one work place (JOB-2.2, JOB-2.3a): no job runs twice, none is
//! lost when a replica is killed, one that was frozen stores nothing when it goes on, and
//! whoever reads the work place learns nothing (JOB-1.4a).

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::interfaces::{
    FoundJob, JobRecord, JobRequest, JobStore, PortFuture, StoreError, Version,
};
use accipiter_core::{JobTimes, ResultItem};
use accipiter_ports::{Identity, ObjectStore, Scope, UtcTimestamp};
use accipiter_storage::places::ObjectKey;
use tokio::sync::watch;

use super::super::jobs::Kept;
use super::observe::{analyst, question, statuses};
use super::replica::Replica;
use super::run::{Kind, Run};
use super::{P1, one_at_a_time};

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

/// The store of the jobs of a replica that a case freezes: from its first part until it thaws,
/// nothing that the replica writes reaches the work place.
struct Freezing {
    store: Arc<dyn JobStore>,
    frozen: watch::Sender<Option<bool>>,
}

impl Freezing {
    /// Waits while the replica is frozen.
    async fn thawed(&self) {
        let mut frozen = self.frozen.subscribe();
        let _ = frozen.wait_for(|frozen| *frozen != Some(true)).await;
    }

    /// Waits until the replica froze.
    async fn froze(&self) {
        let mut frozen = self.frozen.subscribe();
        let _ = frozen.wait_for(Option::is_some).await;
    }
}

impl JobStore for Freezing {
    fn create<'a>(
        &'a self,
        record: &'a JobRecord,
        request: &'a JobRequest,
    ) -> PortFuture<'a, Result<Version, StoreError>> {
        self.store.create(record, request)
    }

    fn list(&self) -> PortFuture<'_, Result<Vec<RequestId>, StoreError>> {
        self.store.list()
    }

    fn find(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<FoundJob>, StoreError>> {
        self.store.find(job_id)
    }

    fn request(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<JobRequest>, StoreError>> {
        self.store.request(job_id)
    }

    fn update<'a>(
        &'a self,
        record: &'a JobRecord,
        expected: &'a Version,
    ) -> PortFuture<'a, Result<Option<Version>, StoreError>> {
        Box::pin(async {
            self.thawed().await;
            self.store.update(record, expected).await
        })
    }

    fn write_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
        part: Vec<u8>,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.frozen.send_if_modified(|frozen| {
                let is_first = frozen.is_none();
                *frozen = frozen.or(Some(true));
                is_first
            });
            self.thawed().await;
            self.store.write_part(job_id, run, number, part).await
        })
    }

    fn read_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
    ) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        self.store.read_part(job_id, run, number)
    }

    fn remove_result(&self, job_id: RequestId, run: u32) -> PortFuture<'_, Result<(), StoreError>> {
        self.store.remove_result(job_id, run)
    }

    fn remove(&self, job_id: RequestId) -> PortFuture<'_, Result<(), StoreError>> {
        self.store.remove(job_id)
    }

    fn remove_strays<'a>(
        &'a self,
        known: &'a BTreeSet<RequestId>,
        before: UtcTimestamp,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        self.store.remove_strays(known, before)
    }
}

/// Makes the replica of `kept` look at the queue often, and share the work place with another.
fn hurry(kept: &mut Kept) {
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

/// The name of the state of `job_id` that `replica` answers.
async fn state(replica: &Replica, job_id: RequestId) -> String {
    let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
    let requested = job_id.to_string();
    let caller = creator();
    let status = replica
        .path
        .job_status(&received, &caller, &requested, None);
    let state = serde_json::to_value(status.await.unwrap().state).unwrap();
    state.as_str().unwrap().to_owned()
}

/// Waits until `replica` answers that `job_id` is `expected`.
async fn until(replica: &Replica, job_id: RequestId, expected: &str) {
    for _ in 0..LOOKS {
        if state(replica, job_id).await == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the job is {}", state(replica, job_id).await);
}

/// The publications that the rows of the result of `job_id` name, as `replica` collects it.
async fn collected(replica: &Replica, job_id: RequestId) -> Vec<String> {
    let received = replica.path.receive(Door::Api, Purpose::Query).unwrap();
    let requested = job_id.to_string();
    let caller = creator();
    let result = replica
        .path
        .collect_job(&received, &caller, &requested, |_| true);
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
fn on_the_server(name: &str) -> Option<Run> {
    run_with_jobs(Run::new(name, &[P1]))
}

fn on_disk(name: &str) -> Option<Run> {
    run_with_jobs(Run::on_disk(name, &[P1]))
}

/// Jobs created on one replica run once each, in either, and each replica gives every result.
fn no_job_runs_twice(run: &Run) {
    let replicas = ["first", "second"].map(|name| run.replica_with(name, hurry));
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
            until(&replicas[1], job_id, "succeeded").await;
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

/// A replica freezes while it stores its result; the other takes its job back once and ends it.
/// With `thaws`, the first goes on then, and stores nothing.
fn a_frozen_replica_loses_its_job(run: &Run, thaws: bool) {
    let mut store = None;
    let first = run.replica_with("first", |kept| {
        hurry(kept);
        let jobs = kept.jobs.as_mut().unwrap();
        let freezing = Arc::new(Freezing {
            store: Arc::clone(&jobs.store),
            frozen: watch::Sender::new(None),
        });
        jobs.store = Arc::clone(&freezing) as _;
        store = Some(freezing);
    });
    let store = store.unwrap();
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
            store.frozen.send_replace(Some(false));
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
        no_job_runs_twice(&run);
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
