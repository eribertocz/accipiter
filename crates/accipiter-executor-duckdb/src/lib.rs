//! `DuckDB` executor and its worker processes (EXD-1 to EXD-6, EXD-8).
//!
//! The engine is compiled into the binary at the version Menura pins, with the extensions of
//! EXD-2.4 only ([`EXPECTED_ENGINE_VERSION`], [`EXTENSIONS`]): `icu` and `parquet` compiled into
//! the engine, and the signed `ducklake` and `sqlite` (`sqlite_scanner`) extensions of the
//! `DuckDB` project embedded in the binary and checked against their pinned SHA-256 before they
//! are loaded. It runs in worker processes, the
//! `accipiter-worker` binary, each with its own engine and one query at a time
//! ([`WorkerPool`], EXD-1.1, EXD-1.2), or inside the main process in single-process mode
//! ([`InProcessEngine`], EXD-1.6). A worker process receives only what EXD-1.3 lists
//! ([`WorkerQuery`]) through its standard streams, and results travel back as Arrow batches
//! (EXD-1.4). Each engine is prepared in the order of EXD-3.2 ([`Preparation`]).
//!
//! An execution ([`ExecutionRequest`]) attaches, read-only, the databases of the adopted
//! publication the plan needs ([`Publication`], EXD-4): `live` `DuckDB` files, and `DuckLake`
//! catalogs pinned to the snapshot of the publication once its version guarantee holds
//! (EXD-4.4 to EXD-4.7). It sends the SQL of the plan unchanged with its parameters bound by
//! position (EXD-5.1 to EXD-5.3), delivers the result as Arrow batches with the types of the
//! plan (EXD-5.4 to EXD-5.6), and is stopped over its rows, its time or on cancellation
//! (EXD-6). Failures carry their code ([`ExecutionError`]). The request
//! path runs plans through [`PoolExecutor`], the executor interface of `accipiter-ports`.
//!
//! The time-zone names of the engine, against which a session's time zone is checked, are read
//! in a worker process of their own with one fixed request ([`read_time_zone_names`], SES-3.3,
//! EXD-2.5).
//!
//! The extensions present are a closed list, fixed when Accipiter is built (EXD-2.4):
//!
//! ```
//! use accipiter_executor_duckdb::EXTENSIONS;
//!
//! assert_eq!(EXTENSIONS, ["icu", "parquet", "ducklake", "sqlite_scanner"]);
//! ```

#![forbid(unsafe_code)]

mod attachment;
mod channel;
mod con4;
mod ducklake;
mod embedded;
mod engine;
mod engine_error;
mod extension_directory;
mod failure;
#[cfg(feature = "fixtures")]
pub mod fixtures;
mod in_process;
mod logical_type;
mod messages;
mod meter;
mod parameters;
mod plan;
mod pool;
mod port;
mod portions;
mod preparation;
mod process;
mod publication;
mod request;
mod results;
mod secret;
mod settings;
mod sources;
mod statement;
mod temporary;
mod time_zones;
mod worker;

pub use accipiter_ports::{
    ByteSize, Clock, DirectoryNotPrivate, ExecutionLimits, MonotonicInstant, PinKind,
    PrivateDirectoryCheck, PublishedCatalog, PublishedTable, TableHealth, TablePin, TableVersion,
    UtcTimestamp,
};
pub use arrow::array::RecordBatch;
pub use engine::EXPECTED_ENGINE_VERSION;
pub use extension_directory::ExtensionRoot;
pub use failure::{EngineMessage, ExecutionError, ExecutorStartFailure, FailureCode, RuntimeCode};
pub use in_process::InProcessEngine;
pub use logical_type::{LogicalType, TimestampPrecision};
pub use messages::{EffectiveLimits, WorkerQuery};
pub use meter::Cancellation;
pub use plan::{CacheKey, DataVersion, ExecutablePlan, PlanParameter, ResultColumn, VersionToken};
pub use pool::{PoolDeclaration, WorkerPool};
pub use port::PoolExecutor;
pub use preparation::{EXTENSIONS, LaneResources, Preparation};
pub use publication::{
    AttachedCatalog, AttachedDatabase, NamedRelation, PinnedSnapshot, Publication,
    PublicationSources, SourceKeys, read_paths,
};
pub use request::ExecutionRequest;
pub use secret::SecretText;
pub use settings::{Deployment, ExecutorMode, ExecutorSettings, InProcessNotAllowed, Recycling};
pub use sources::check_source;
pub use time_zones::{
    TimeZoneReadFailure, TimeZoneReading, read_time_zone_names, read_time_zone_names_expecting,
};
pub use worker::{WorkerExit, serve};
