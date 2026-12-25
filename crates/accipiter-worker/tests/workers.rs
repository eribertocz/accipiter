//! EXD-1, EXD-2.2 and EXD-3.5 through real worker processes of this binary.

#![cfg(test)]

mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_executor_duckdb::fixtures::METRIC_TARGET;
use accipiter_executor_duckdb::{
    DirectoryNotPrivate, EXPECTED_ENGINE_VERSION, ExecutionError, ExecutorStartFailure,
    FailureCode, PrivateDirectoryCheck, WorkerPool,
};
use common::{
    Context, Directories, HandClock, bigint, declaration, in_process, integer, kill, pool, rows,
    run, run_in_process, simple, text,
};

#[test]
fn exd_1_1_queries_run_in_worker_processes() {
    let (pool, _) = pool("separate", 1, 100);
    let ids = pool.process_ids();
    assert_eq!(ids.len(), 1);
    assert_ne!(ids[0], std::process::id());
    let batches = run(
        &pool,
        &simple("SELECT 42 AS answer", &[("answer", integer(), false)]),
    )
    .unwrap();
    assert_eq!(rows(&batches), 1);
}

#[test]
fn exd_1_2_each_process_runs_one_query_at_a_time() {
    let (pool, _) = pool("one-at-a-time", 2, 100);
    let pool = Arc::new(pool);
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let pool = Arc::clone(&pool);
            std::thread::spawn(move || {
                let plan = simple(
                    "SELECT count(*) AS n FROM range(3000000)",
                    &[("n", bigint(), false)],
                );
                run(&pool, &plan).map(|batches| rows(&batches))
            })
        })
        .collect();
    for thread in threads {
        assert_eq!(thread.join().unwrap(), Ok(1));
    }
    assert_eq!(pool.process_ids().len(), 2);
}

#[test]
fn exd_1_4_results_travel_as_arrow_batches() {
    let (pool, _) = pool("arrow", 1, 100);
    let plan = simple(
        "SELECT range AS n, 'x' || range AS label FROM range(5000)",
        &[("n", bigint(), false), ("label", text(), false)],
    );
    let batches = run(&pool, &plan).unwrap();
    assert_eq!(rows(&batches), 5000);
    let schema = batches[0].schema();
    let names: Vec<&str> = schema
        .fields()
        .iter()
        .map(|field| field.name().as_str())
        .collect();
    assert_eq!(names, ["n", "label"]);
}

#[test]
fn exd_1_5_a_lost_process_fails_the_request_and_is_replaced() {
    let (pool, _) = pool("lost", 1, 100);
    let pool = Arc::new(pool);
    let lost = pool.process_ids()[0];
    let running = {
        let pool = Arc::clone(&pool);
        std::thread::spawn(move || {
            run(
                &pool,
                &simple(
                    "SELECT count(*) AS n FROM range(100000000000) AS a WHERE a.range % 7 = 3",
                    &[("n", bigint(), false)],
                ),
            )
        })
    };
    std::thread::sleep(Duration::from_millis(500));
    kill(lost);
    let outcome = running.join().unwrap();
    assert_eq!(outcome.unwrap_err(), ExecutionError::WorkerLost);
    assert!(matches!(
        ExecutionError::WorkerLost.code(),
        Some(FailureCode::Accipiter(code)) if code.text() == "ACC_EXD_WORKER_LOST"
    ));
    let replaced = pool.process_ids();
    assert_eq!(replaced.len(), 1);
    assert_ne!(replaced[0], lost);
    assert_eq!(rows(&run(&pool, &one()).unwrap()), 1);
}

/// The metrics that `act` tells, each event as its fields.
fn told<T>(act: impl FnOnce() -> T) -> (T, Vec<String>) {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let subscriber = Recorder(Arc::clone(&captured));
    // With a single registered dispatcher, `tracing` caches the interest of a callsite from the
    // default of whichever thread reaches it first; another test of this binary reaches the
    // metrics in a thread without a subscriber, and would cache "never" for them. A second
    // registered dispatcher makes the interest come from every registered dispatcher instead.
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let done = tracing::subscriber::with_default(subscriber, act);
    let events = captured.lock().unwrap();
    (done, events.iter().map(|fields| fields.join(" ")).collect())
}

/// The event of the gauge of the processes alive.
fn alive(count: u64) -> String {
    format!("metric=\"accipiter_workers_alive\" lane=\"screen\" value={count}")
}

/// The event of one process replaced for `reason`.
fn replaced(reason: &str) -> String {
    format!(
        "metric=\"accipiter_workers_replaced_total\" lane=\"screen\" reason=\"{reason}\" value=1"
    )
}

#[test]
fn exd_1_5_the_lost_process_raises_the_worker_lost_alarm() {
    let (pool, _) = pool("alarm", 1, 100);
    let lost = pool.process_ids()[0];
    kill(lost);
    std::thread::sleep(Duration::from_millis(200));
    let (outcome, events) = told(|| run(&pool, &one()));
    assert_eq!(outcome.unwrap_err(), ExecutionError::WorkerLost);
    let alarm = "metric=\"accipiter_alarms_total\" type=\"worker_lost\" value=1";
    assert_eq!(events, [alarm.to_owned(), replaced("lost")]);
}

#[test]
fn ops_5_4_the_processes_alive_are_told_as_they_start_die_and_stop() {
    let (pool, events) = told(|| pool("alive", 2, 100).0);
    assert_eq!(events, [alive(2)]);
    let (_, events) = told(|| run(&pool, &one()).unwrap());
    assert_eq!(events, [] as [String; 0], "nothing changed");
    pool.process_ids().into_iter().for_each(kill);
    std::thread::sleep(Duration::from_millis(200));
    let (ready, events) = told(|| pool.has_ready_worker());
    assert_eq!((ready, events), (false, vec![alive(0)]));
    let (outcome, events) = told(|| run(&pool, &one()));
    assert_eq!(outcome.unwrap_err(), ExecutionError::WorkerLost);
    assert_eq!(events.last(), Some(&alive(1)));
    let ((), events) = told(|| pool.stop());
    assert_eq!(events, [alive(0)]);
}

#[test]
fn ops_5_4_a_process_past_its_queries_is_told_as_recycled() {
    let (pool, _) = pool("recycled", 1, 1);
    let (_, events) = told(|| run(&pool, &one()).unwrap());
    assert_eq!(events, [replaced("recycled")]);
}

#[test]
fn exd_1_6_in_process_runs_inside_the_main_process() {
    let engine = in_process("in-process", Arc::new(HandClock::default()));
    let context = Context::default();
    let plan = simple("SELECT 7 AS n", &[("n", integer(), false)]);
    assert_eq!(rows(&run_in_process(&engine, &plan, &context).unwrap()), 1);
    let broken = simple("SELECT broken FROM", &[("n", integer(), false)]);
    let failure = run_in_process(&engine, &broken, &context).unwrap_err();
    assert!(matches!(failure, ExecutionError::Engine(_)));
}

#[test]
fn exd_1_7_a_process_is_replaced_after_its_queries() {
    let (pool, _) = pool("max-queries", 1, 2);
    let first = pool.process_ids()[0];
    run(&pool, &one()).unwrap();
    assert_eq!(pool.process_ids(), [first]);
    run(&pool, &one()).unwrap();
    let second = pool.process_ids()[0];
    assert_ne!(second, first);
}

#[test]
fn exd_1_7_a_process_is_replaced_after_its_lifetime() {
    let (pool, clock) = pool("lifetime", 1, 100);
    let first = pool.process_ids()[0];
    run(&pool, &one()).unwrap();
    assert_eq!(pool.process_ids(), [first]);
    clock.advance(3600);
    run(&pool, &one()).unwrap();
    assert_ne!(pool.process_ids()[0], first);
}

#[test]
fn exd_2_2_another_engine_version_stops_the_start() {
    let failure = WorkerPool::start_expecting(
        declaration("version", 1, 100),
        &Directories,
        Arc::new(HandClock::default()),
        "v0.0.1",
    )
    .unwrap_err();
    assert_eq!(failure, ExecutorStartFailure::EngineVersion);
    assert!(
        failure
            .startup_code()
            .is_some_and(|code| code.text() == "ACC_EXD_ENGINE_VERSION")
    );
    assert_ne!(EXPECTED_ENGINE_VERSION, "v0.0.1");
}

#[test]
fn exd_3_5_the_temporary_directory_is_emptied_at_start_and_end() {
    let declaration = declaration("emptied", 1, 100);
    let directory = declaration.temporary_root.join("worker-0");
    fs::create_dir_all(directory.join("left-over")).unwrap();
    fs::write(directory.join("left-over").join("block"), b"x").unwrap();
    let pool =
        WorkerPool::start(declaration, &Directories, Arc::new(HandClock::default())).unwrap();
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
    run(&pool, &one()).unwrap();
    fs::write(directory.join("written-meanwhile"), b"y").unwrap();
    drop(pool);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
}

#[test]
fn exd_3_5a_each_worker_has_an_extension_directory_removed_after_it_exits() {
    let declaration = declaration("extension-directories", 1, 100);
    let extensions = declaration.temporary_root.join("extensions");
    fs::create_dir_all(extensions.join("4294967295")).unwrap();
    fs::write(
        extensions
            .join("4294967295")
            .join("ducklake.duckdb_extension"),
        b"left by a process that no longer runs",
    )
    .unwrap();
    let pool =
        WorkerPool::start(declaration, &Directories, Arc::new(HandClock::default())).unwrap();
    assert!(!extensions.join("4294967295").exists());
    let worker = pool.process_ids()[0];
    let held = extensions
        .join(worker.to_string())
        .join("ducklake.duckdb_extension");
    assert!(held.is_file());
    assert_eq!(fs::read_dir(&extensions).unwrap().count(), 1);
    drop(pool);
    assert!(!extensions.join(worker.to_string()).exists());
}

#[test]
fn exd_3_5_a_temporary_directory_that_is_not_private_stops_the_start() {
    #[derive(Debug)]
    struct NotPrivate;
    impl PrivateDirectoryCheck for NotPrivate {
        fn create(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
            Err(DirectoryNotPrivate)
        }
        fn check(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
            Err(DirectoryNotPrivate)
        }
    }
    let failure = WorkerPool::start(
        declaration("not-private", 1, 100),
        &NotPrivate,
        Arc::new(HandClock::default()),
    )
    .unwrap_err();
    assert_eq!(failure, ExecutorStartFailure::TemporaryDirectoryNotPrivate);
}

fn one() -> accipiter_executor_duckdb::ExecutablePlan {
    simple("SELECT 1 AS n", &[("n", integer(), false)])
}

/// Records the fields of every metric event.
struct Recorder(Arc<Mutex<Vec<Vec<String>>>>);

struct Fields(Vec<String>);

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.push(format!("{}={value:?}", field.name()));
    }
}

impl tracing::Subscriber for Recorder {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        if event.metadata().target() == METRIC_TARGET {
            let mut fields = Fields(Vec::new());
            event.record(&mut fields);
            self.0.lock().unwrap().push(fields.0);
        }
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}
