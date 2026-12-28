//! The replica of the tests of the lanes: that of `isolation_support`, with the worker processes of
//! several lanes behind a gate the test closes, so that a query lasts as long as the test needs.

#![allow(dead_code, reason = "each test uses a part of the helpers")]

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use accipiter_executor_duckdb::{ExtensionRoot, LaneResources, PoolExecutor, WorkerPool};
use accipiter_limits::{
    CircuitSettings, LaneLimits, LaneSettings, Limits, LimitsSettings, declared_memory,
};
use accipiter_ports::{
    ByteSize, CircuitChange, Execution, ExecutionFailure, ExecutionLimits, Executor, Lane,
    LimitsMonitor, SystemClock,
};

use arrow::array::RecordBatch;

use crate::isolation_support::exchanges::Answer;
use crate::isolation_support::lake::{DATA_SOURCE, Fixture, ISOLATION};
use crate::isolation_support::{Clients, Lanes, Replica, data_sources, declaration};
use crate::session_pin_support::{Directories, NoKeys};

/// The settings of the lanes `names`, each with one worker process, a queue of one request that
/// waits up to `queue_wait`, and a circuit breaker that opens at two failures.
pub fn settings(names: &[&str], queue_wait: Duration) -> LimitsSettings {
    let count = |count: u64| NonZeroU64::new(count).unwrap();
    let defaults = LaneLimits {
        requests_per_minute: count(1_000),
        concurrent_requests: count(100),
        timeout: Duration::from_secs(60),
        max_rows: 1_000,
        max_result_bytes: ByteSize::new(64 << 20),
        worker_memory: ByteSize::new(256 << 20),
        worker_temp: ByteSize::new(64 << 20),
    };
    let lane = LaneSettings {
        limits: defaults,
        workers: NonZeroU64::MIN,
        worker_threads: NonZeroU32::MIN,
        queue_length: count(1),
        queue_wait,
        daily_quota_seconds: None,
    };
    let lanes: Vec<_> = names
        .iter()
        .map(|&name| (Lane::new(name.to_owned()), lane))
        .collect();
    LimitsSettings {
        defaults,
        memory: declared_memory(&lanes, 0, 0, None),
        lanes,
        overrides: Vec::new(),
        sources: BTreeMap::from([(DATA_SOURCE.to_owned(), None)]),
        circuit: CircuitSettings {
            failures_to_open: count(2),
            probe_interval: Duration::from_secs(1),
        },
    }
}

/// What the lanes did, and the gate before their worker processes.
#[derive(Default)]
pub struct Watch {
    state: Mutex<Watched>,
    changed: Condvar,
}

/// What a [`Watch`] saw.
#[derive(Default)]
struct Watched {
    /// The lane whose queries wait until the test lets them through.
    closed: Option<String>,
    /// The queries that reached the worker processes, by lane.
    reached: Vec<String>,
    /// The requests in the queue of each lane.
    queued: BTreeMap<String, u64>,
    /// Each circuit breaker that opened, `true`, or closed.
    circuits: Vec<(String, bool)>,
    /// The first answer without a result of a request given to [`Watch::expected`].
    failed: Option<String>,
}

impl Watch {
    /// Closes the gate of `lane`, or opens the one that was closed.
    pub fn close(&self, lane: Option<&str>) {
        self.state.lock().unwrap().closed = lane.map(str::to_owned);
        self.changed.notify_all();
    }

    /// The lanes of the queries that reached the worker processes, in order.
    pub fn reached(&self) -> Vec<String> {
        self.state.lock().unwrap().reached.clone()
    }

    /// What the circuit breakers did, in order.
    pub fn circuits(&self) -> Vec<(String, bool)> {
        self.state.lock().unwrap().circuits.clone()
    }

    /// `answer`, that of a request which the test needs in progress: when it has no result, what
    /// waits for the request to get somewhere fails at once with this answer.
    pub fn expected(&self, answer: Answer) -> Answer {
        if answer.status != 200 {
            self.change(|watched| {
                watched.failed.get_or_insert_with(|| answer.text());
            });
        }
        answer
    }

    /// Waits until `count` queries reached the worker processes.
    pub fn until_reached(&self, count: usize) {
        self.until_requests(|watched| watched.reached.len() >= count);
    }

    /// Waits until the queue of `lane` holds `count` requests.
    pub fn until_queued(&self, lane: &str, count: u64) {
        self.until_requests(|watched| watched.queued.get(lane) == Some(&count));
    }

    /// Waits until `condition`, or fails as soon as a request it needs has failed.
    fn until_requests(&self, condition: impl Fn(&Watched) -> bool) {
        self.until(|watched| watched.failed.is_some() || condition(watched));
        let state = self.state.lock().unwrap();
        let failed = state.failed.clone();
        let happened = condition(&state);
        drop(state);
        assert!(happened, "a request in progress ended: {failed:?}");
    }

    fn until(&self, condition: impl Fn(&Watched) -> bool) {
        let state = self.state.lock().unwrap();
        let patience = Duration::from_secs(60);
        let (_state, waited) = self
            .changed
            .wait_timeout_while(state, patience, |watched| !condition(watched))
            .unwrap();
        assert!(!waited.timed_out(), "it does not happen");
    }

    fn change(&self, change: impl FnOnce(&mut Watched)) {
        change(&mut self.state.lock().unwrap());
        self.changed.notify_all();
    }
}

impl LimitsMonitor for Watch {
    fn occupancy(&self, lane: &Lane, _busy: u64, queued: u64) {
        let lane = lane.as_str().to_owned();
        self.change(|watched| {
            watched.queued.insert(lane, queued);
        });
    }

    fn waited(&self, _lane: &Lane, _wait: Duration) {}

    fn circuit(&self, change: &CircuitChange) {
        let told = (change.source.clone(), change.opened);
        self.change(|watched| watched.circuits.push(told));
    }

    fn declared(&self, _source: &str) {}
}

/// The worker processes of one lane behind the gate of the test.
struct Gated {
    lane: String,
    /// The time limit of the lane, also of the plans, to which Menura gives 30 seconds: a debug
    /// build takes more for the largest result of the tests.
    timeout: Duration,
    workers: PoolExecutor,
    watch: Arc<Watch>,
}

impl Executor for Gated {
    fn serves(&self, dialect: &str, data_source: &str) -> bool {
        self.workers.serves(dialect, data_source)
    }

    fn runs_in(&self, lane: &Lane) -> bool {
        self.workers.runs_in(lane)
    }

    fn dialect(&self) -> &str {
        self.workers.dialect()
    }

    fn engine_version(&self) -> &str {
        self.workers.engine_version()
    }

    fn execute(
        &self,
        execution: &Execution<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionFailure> {
        self.watch
            .change(|watched| watched.reached.push(self.lane.clone()));
        self.watch
            .until(|watched| watched.closed.as_ref() != Some(&self.lane));
        let limits = execution.limits;
        let limits = ExecutionLimits::new(
            self.timeout,
            limits.max_rows(),
            limits.max_result_bytes(),
            limits.worker_memory(),
            limits.worker_temp(),
        );
        let execution = Execution {
            limits: &limits,
            ..*execution
        };
        self.workers.execute(&execution, deliver)
    }
}

/// The replica of the test `test` with the lanes of `settings`, and its watch; `None` when an
/// upstream input is absent outside CI.
pub fn replica(test: &str, settings: &LimitsSettings) -> Option<(Replica, Arc<Watch>)> {
    replica_over(test, settings, &ISOLATION)
}

/// As [`replica`], over `fixture`.
pub fn replica_over(
    test: &str,
    settings: &LimitsSettings,
    fixture: &Fixture,
) -> Option<(Replica, Arc<Watch>)> {
    replica_for(test, settings, fixture, Clients::default())
}

/// As [`replica_over`], whose clients take at most `clients`.
pub fn replica_for(
    test: &str,
    settings: &LimitsSettings,
    fixture: &Fixture,
    clients: Clients,
) -> Option<(Replica, Arc<Watch>)> {
    let watch = Arc::new(Watch::default());
    let lanes = |program: PathBuf, root: &Path| {
        let extensions = ExtensionRoot::default();
        let gated = |(lane, settings): &(Lane, LaneSettings)| {
            let clock = Arc::new(SystemClock::new());
            let mut declaration = declaration(program.clone(), root);
            declaration.resources = LaneResources::new(
                settings.limits.worker_memory.bytes(),
                settings.worker_threads,
                settings.limits.worker_temp.bytes(),
            );
            let pool =
                WorkerPool::start_in(lane.clone(), declaration, &Directories, &extensions, clock);
            let pool = Arc::new(pool.unwrap());
            let workers = PoolExecutor::new(pool, data_sources(), Arc::new(NoKeys));
            Arc::new(Gated {
                lane: lane.as_str().to_owned(),
                timeout: settings.limits.timeout,
                workers: workers.of_lane(lane.clone()),
                watch: Arc::clone(&watch),
            }) as Arc<dyn Executor>
        };
        Lanes {
            limits: Limits::new(
                settings,
                Arc::new(SystemClock::new()),
                Arc::clone(&watch) as _,
            ),
            executors: settings.lanes.iter().map(gated).collect(),
        }
    };
    let replica = Replica::start_clients(test, fixture, clients, &lanes)?;
    Some((replica, watch))
}
