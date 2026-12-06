//! EXD-1, EXD-2.2 and EXD-3.5 through real worker processes of this binary.

#![cfg(test)]

use std::fs;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_executor_duckdb::{
    Clock, DirectoryNotPrivate, EXPECTED_ENGINE_VERSION, EffectiveLimits, ExecutionError,
    ExecutorStartFailure, InProcessEngine, LaneResources, MonotonicInstant, PoolDeclaration,
    PrivateDirectoryCheck, RecordBatch, Recycling, UtcTimestamp, WorkerPool, WorkerQuery,
};

/// A monotonic clock moved by hand.
#[derive(Debug, Default)]
struct HandClock(AtomicU64);

impl HandClock {
    fn advance(&self, seconds: u64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Clock for HandClock {
    fn now_utc(&self) -> UtcTimestamp {
        UtcTimestamp::from_unix_nanoseconds(0)
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        MonotonicInstant::from_origin(Duration::from_secs(self.0.load(Ordering::SeqCst)))
    }
}

/// Creates directories and takes every one as private; the real check is tested in
/// `accipiter-storage`.
#[derive(Debug)]
struct Directories;

impl PrivateDirectoryCheck for Directories {
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        fs::create_dir_all(path).map_err(|_| DirectoryNotPrivate)
    }

    fn check(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
        Ok(())
    }
}

fn root(test: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("accipiter-workers-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn declaration(test: &str, workers: usize, max_queries: u64) -> PoolDeclaration {
    PoolDeclaration {
        program: PathBuf::from(env!("CARGO_BIN_EXE_accipiter-worker")),
        workers: NonZeroUsize::new(workers).unwrap(),
        resources: resources(),
        temporary_root: root(test),
        source_locations: Vec::new(),
        recycling: Recycling::new(
            NonZeroU64::new(max_queries).unwrap(),
            Duration::from_secs(3600),
        ),
    }
}

fn resources() -> LaneResources {
    LaneResources::new(256 << 20, NonZeroU32::new(1).unwrap(), 64 << 20)
}

fn pool(test: &str, workers: usize, max_queries: u64) -> (WorkerPool, Arc<HandClock>) {
    let clock = Arc::new(HandClock::default());
    let pool = WorkerPool::start(
        declaration(test, workers, max_queries),
        &Directories,
        clock.clone(),
    )
    .unwrap();
    (pool, clock)
}

fn query(sql: &str) -> WorkerQuery {
    WorkerQuery {
        sql: sql.to_owned(),
        parameters: Vec::new(),
        limits: EffectiveLimits {
            timeout_seconds: 30,
            max_rows: 1_000_000,
            max_result_bytes: 512 << 20,
            memory_bytes: 256 << 20,
        },
        publication: "publication-1".to_owned(),
    }
}

fn rows(batches: &[RecordBatch]) -> usize {
    batches.iter().map(RecordBatch::num_rows).sum()
}

/// Ends the process `process_id`, as an operator or the system would.
fn kill(process_id: u32) {
    let status = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &process_id.to_string()])
            .output()
            .unwrap()
            .status
    } else {
        std::process::Command::new("kill")
            .args(["-9", &process_id.to_string()])
            .output()
            .unwrap()
            .status
    };
    assert!(status.success());
}

#[test]
fn exd_1_1_queries_run_in_worker_processes() {
    let (pool, _) = pool("separate", 1, 100);
    let ids = pool.process_ids();
    assert_eq!(ids.len(), 1);
    assert_ne!(ids[0], std::process::id());
    let batches = pool.execute(&query("SELECT 42 AS answer")).unwrap();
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
                pool.execute(&query("SELECT count(*) FROM range(3000000)"))
                    .map(|batches| rows(&batches))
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
    let batches = pool
        .execute(&query(
            "SELECT range AS n, 'x' || range AS label FROM range(5000)",
        ))
        .unwrap();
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
            pool.execute(&query(
                "SELECT count(*) FROM range(100000000000) AS a WHERE a.range % 7 = 3",
            ))
        })
    };
    std::thread::sleep(Duration::from_millis(500));
    kill(lost);
    let outcome = running.join().unwrap();
    assert_eq!(outcome.unwrap_err(), ExecutionError::WorkerLost);
    assert_eq!(
        ExecutionError::WorkerLost.code().text(),
        "ACC_EXD_WORKER_LOST"
    );
    let replaced = pool.process_ids();
    assert_eq!(replaced.len(), 1);
    assert_ne!(replaced[0], lost);
    assert_eq!(rows(&pool.execute(&query("SELECT 1")).unwrap()), 1);
}

#[test]
fn exd_1_5_the_lost_process_raises_the_worker_lost_alarm() {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let subscriber = Recorder(Arc::clone(&captured));
    let (pool, _) = pool("alarm", 1, 100);
    let lost = pool.process_ids()[0];
    kill(lost);
    std::thread::sleep(Duration::from_millis(200));
    let outcome =
        tracing::subscriber::with_default(subscriber, || pool.execute(&query("SELECT 1")));
    assert_eq!(outcome.unwrap_err(), ExecutionError::WorkerLost);
    assert_eq!(
        *captured.lock().unwrap(),
        vec![vec![
            "metric=\"accipiter_alarms_total\"".to_owned(),
            "type=\"worker_lost\"".to_owned(),
            "value=1".to_owned(),
        ]]
    );
}

#[test]
fn exd_1_6_in_process_runs_inside_the_main_process() {
    let engine =
        InProcessEngine::start(resources(), &root("in-process"), Vec::new(), &Directories).unwrap();
    let batches = engine.execute(&query("SELECT 7 AS n")).unwrap();
    assert_eq!(rows(&batches), 1);
    let failure = engine.execute(&query("SELECT broken FROM")).unwrap_err();
    assert_eq!(failure, ExecutionError::Engine);
}

#[test]
fn exd_1_7_a_process_is_replaced_after_its_queries() {
    let (pool, _) = pool("max-queries", 1, 2);
    let first = pool.process_ids()[0];
    pool.execute(&query("SELECT 1")).unwrap();
    assert_eq!(pool.process_ids(), [first]);
    pool.execute(&query("SELECT 1")).unwrap();
    let second = pool.process_ids()[0];
    assert_ne!(second, first);
}

#[test]
fn exd_1_7_a_process_is_replaced_after_its_lifetime() {
    let (pool, clock) = pool("lifetime", 1, 100);
    let first = pool.process_ids()[0];
    pool.execute(&query("SELECT 1")).unwrap();
    assert_eq!(pool.process_ids(), [first]);
    clock.advance(3600);
    pool.execute(&query("SELECT 1")).unwrap();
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
    pool.execute(&query("SELECT 1")).unwrap();
    fs::write(directory.join("written-meanwhile"), b"y").unwrap();
    drop(pool);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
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
        if event.metadata().target() == "accipiter::metric" {
            let mut fields = Fields(Vec::new());
            event.record(&mut fields);
            self.0.lock().unwrap().push(fields.0);
        }
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}
