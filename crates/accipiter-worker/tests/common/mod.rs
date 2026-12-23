//! What the tests of the worker processes share: a clock moved by hand, directories taken as
//! private, pools, plans and publications built for a test, and an execution that collects its
//! batches.

#![allow(dead_code, reason = "each test file uses a part of this module")]

use std::fs;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use accipiter_executor_duckdb::{
    ByteSize, Cancellation, Clock, DirectoryNotPrivate, ExecutablePlan, ExecutionError,
    ExecutionLimits, ExecutionRequest, InProcessEngine, LaneResources, MonotonicInstant, PinKind,
    PoolDeclaration, PrivateDirectoryCheck, Publication, PublishedCatalog, PublishedTable,
    RecordBatch, Recycling, SecretText, SourceKeys, TablePin, TableVersion, UtcTimestamp,
    WorkerPool,
};

/// A monotonic clock moved by hand, in seconds, or by one step at each reading.
#[derive(Debug, Default)]
pub struct HandClock {
    seconds: AtomicU64,
    step_milliseconds: AtomicU64,
    milliseconds: AtomicU64,
}

impl HandClock {
    /// Moves the clock `seconds` forward.
    pub fn advance(&self, seconds: u64) {
        self.seconds.fetch_add(seconds, Ordering::SeqCst);
    }

    /// Moves the clock `milliseconds` forward at each later reading.
    pub fn step_each_reading(&self, milliseconds: u64) {
        self.step_milliseconds.store(milliseconds, Ordering::SeqCst);
    }
}

impl Clock for HandClock {
    fn now_utc(&self) -> UtcTimestamp {
        UtcTimestamp::from_unix_nanoseconds(0)
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        let step = self.step_milliseconds.load(Ordering::SeqCst);
        let milliseconds = self.milliseconds.fetch_add(step, Ordering::SeqCst) + step;
        MonotonicInstant::from_origin(
            Duration::from_secs(self.seconds.load(Ordering::SeqCst))
                + Duration::from_millis(milliseconds),
        )
    }
}

/// Creates directories and takes every one as private; the real check is tested in
/// `accipiter-storage`.
#[derive(Debug)]
pub struct Directories;

impl PrivateDirectoryCheck for Directories {
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        fs::create_dir_all(path).map_err(|_| DirectoryNotPrivate)
    }

    fn check(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
        Ok(())
    }
}

/// The keys of encrypted sources: one key for every table, or none.
#[derive(Debug, Default)]
pub struct Keys(pub Option<&'static str>);

impl SourceKeys for Keys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        self.0.map(|key| SecretText::new(key.to_owned()))
    }
}

/// An empty directory of its own for the test `test`.
pub fn root(test: &str) -> PathBuf {
    let path =
        std::env::temp_dir().join(format!("accipiter-workers-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

pub fn resources() -> LaneResources {
    LaneResources::new(256 << 20, NonZeroU32::new(1).unwrap(), 64 << 20)
}

pub fn declaration(test: &str, workers: usize, max_queries: u64) -> PoolDeclaration {
    let root = root(test);
    PoolDeclaration {
        program: PathBuf::from(env!("CARGO_BIN_EXE_accipiter-worker")),
        workers: NonZeroUsize::new(workers).unwrap(),
        resources: resources(),
        temporary_root: root.join("temporary"),
        source_locations: Vec::new(),
        recycling: Recycling::new(
            NonZeroU64::new(max_queries).unwrap(),
            Duration::from_secs(3600),
        ),
        cancel_grace: Duration::from_secs(5),
    }
}

/// The directory of the data files of the test of `declaration`. Its processes start prepared for
/// no location, the publication without tables of [`Context::default`], and each request
/// prepares one for the locations of its publication (EXD-3.2, EXD-4.8).
pub fn data_directory(declaration: &PoolDeclaration) -> PathBuf {
    let root = declaration.temporary_root.parent().unwrap();
    let directory = root.join("data");
    fs::create_dir_all(&directory).unwrap();
    directory
}

pub fn pool_of(declaration: PoolDeclaration) -> (WorkerPool, Arc<HandClock>) {
    let clock = Arc::new(HandClock::default());
    let pool = WorkerPool::start(declaration, &Directories, clock.clone()).unwrap();
    (pool, clock)
}

pub fn pool(test: &str, workers: usize, max_queries: u64) -> (WorkerPool, Arc<HandClock>) {
    pool_of(declaration(test, workers, max_queries))
}

pub fn in_process(test: &str, clock: Arc<HandClock>) -> InProcessEngine {
    InProcessEngine::start(resources(), &root(test), Vec::new(), &Directories, clock).unwrap()
}

/// A plan of `sql` whose result has `columns`, `(name, logical type, nullable)`, which reads
/// the relations `sources` and binds `parameters`, tied to no data version.
pub fn plan(
    sql: &str,
    columns: &[(&str, serde_json::Value, bool)],
    sources: &[&str],
    parameters: serde_json::Value,
) -> ExecutablePlan {
    plan_with_versions(sql, columns, sources, parameters, serde_json::Value::Null)
}

/// A plan as [`plan`] makes it, whose cache key has `data_versions` (Menura PLN-3.3).
pub fn plan_with_versions(
    sql: &str,
    columns: &[(&str, serde_json::Value, bool)],
    sources: &[&str],
    parameters: serde_json::Value,
    data_versions: serde_json::Value,
) -> ExecutablePlan {
    let result_schema: Vec<serde_json::Value> = columns
        .iter()
        .map(|(name, logical_type, nullable)| {
            serde_json::json!({"name": name, "role": "metric", "logical_type": logical_type,
                "physical_type": "ANY", "nullable": nullable})
        })
        .collect();
    let physical_inputs: Vec<serde_json::Value> = sources
        .iter()
        .map(|source| serde_json::json!({"source": source, "column": "c"}))
        .collect();
    let mut document = serde_json::json!({
        "data_source": "test:data",
        "sql": sql,
        "result_schema": result_schema,
        "limits": {"timeout_ms": 30000, "max_rows": null},
        "lineage": [{"output": "x", "physical_inputs": physical_inputs}],
        "cache_key": {"key": "k", "plan_hash": "p"},
    });
    document["parameters"] = parameters;
    document["cache_key"]["data_versions"] = data_versions;
    ExecutablePlan::from_json(document.to_string().as_bytes()).unwrap()
}

/// A plan of `sql` with no source and no parameter.
pub fn simple(sql: &str, columns: &[(&str, serde_json::Value, bool)]) -> ExecutablePlan {
    plan(sql, columns, &[], serde_json::json!([]))
}

pub fn bigint() -> serde_json::Value {
    serde_json::json!({"kind": "integer", "bits": 64, "signed": true})
}

pub fn integer() -> serde_json::Value {
    serde_json::json!({"kind": "integer", "bits": 32, "signed": true})
}

pub fn text() -> serde_json::Value {
    serde_json::json!({"kind": "text"})
}

/// A live `duckdb` table of the publication, whose `physical` is its `name` (EXD-4.1a).
pub fn live_table(name: &str, location: &Path) -> PublishedTable {
    PublishedTable::live(
        name.to_owned(),
        "duckdb".to_owned(),
        location.to_string_lossy().into_owned(),
    )
}

/// The `physical` Mergus gives the table `name`: `<name>__<8 hexadecimal digits>`, stored as one
/// identifier with its dots (MG-REQ-1201.2, TST-3.5).
pub fn physical(name: &str) -> String {
    format!("{name}__4f6c20f8")
}

/// A `DuckLake` table of the publication, of the catalog `ducklake:<metadata>` pinned at
/// `snapshot_id`, with its data in `data_path` when given; its `data_token` is `snapshot_id`,
/// and its `physical` is that of [`physical`].
pub fn ducklake_table(
    name: &str,
    metadata: &Path,
    snapshot_id: u64,
    data_path: Option<&Path>,
) -> PublishedTable {
    let location = format!("ducklake:{}", metadata.to_string_lossy());
    PublishedTable {
        physical: physical(name),
        pin: TablePin {
            kind: PinKind::DucklakeSnapshot,
            snapshot_id: Some(snapshot_id.to_string()),
            version: TableVersion::DataToken(snapshot_id.to_string()),
        },
        catalog: Some(PublishedCatalog {
            engine: "ducklake".to_owned(),
            location: location.clone(),
            snapshot_id: snapshot_id.to_string(),
            data_path: data_path.map(|path| path.to_string_lossy().into_owned()),
        }),
        ..PublishedTable::live(name.to_owned(), "ducklake".to_owned(), location)
    }
}

pub fn publication(tables: Vec<PublishedTable>) -> Publication {
    Publication {
        id: "4bf92f3577b34da6a3ce929d0e0e4736".to_owned(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(i128::MAX),
        tables,
    }
}

pub fn limits(timeout: Duration, max_rows: u64) -> ExecutionLimits {
    ExecutionLimits::new(
        timeout,
        max_rows,
        ByteSize::new(512 << 20),
        ByteSize::new(256 << 20),
        ByteSize::new(64 << 20),
    )
}

/// What an execution needs besides its plan.
pub struct Context {
    pub publication: Publication,
    pub limits: ExecutionLimits,
    pub cancellation: Cancellation,
    pub keys: Keys,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            publication: publication(Vec::new()),
            limits: limits(Duration::from_secs(30), 1_000_000),
            cancellation: Cancellation::default(),
            keys: Keys::default(),
        }
    }
}

impl Context {
    pub fn request<'a>(&'a self, plan: &'a ExecutablePlan) -> ExecutionRequest<'a> {
        ExecutionRequest {
            plan,
            publication: &self.publication,
            limits: &self.limits,
            cancellation: &self.cancellation,
            keys: &self.keys,
        }
    }
}

/// Executes `plan` in `pool` with `context` and collects its batches.
pub fn run_in(
    pool: &WorkerPool,
    plan: &ExecutablePlan,
    context: &Context,
) -> Result<Vec<RecordBatch>, ExecutionError> {
    let mut batches = Vec::new();
    pool.execute(&context.request(plan), &mut |batch| batches.push(batch))?;
    Ok(batches)
}

/// Executes `plan` in `pool` and collects its batches.
pub fn run(pool: &WorkerPool, plan: &ExecutablePlan) -> Result<Vec<RecordBatch>, ExecutionError> {
    run_in(pool, plan, &Context::default())
}

/// Executes `plan` in the main process with `context` and collects its batches.
pub fn run_in_process(
    engine: &InProcessEngine,
    plan: &ExecutablePlan,
    context: &Context,
) -> Result<Vec<RecordBatch>, ExecutionError> {
    let mut batches = Vec::new();
    engine.execute(&context.request(plan), &mut |batch| batches.push(batch))?;
    Ok(batches)
}

pub fn rows(batches: &[RecordBatch]) -> usize {
    batches.iter().map(RecordBatch::num_rows).sum()
}

/// Ends the process `process_id`, as an operator or the system would.
pub fn kill(process_id: u32) {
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
