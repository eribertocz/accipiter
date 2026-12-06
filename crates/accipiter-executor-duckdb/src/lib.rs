//! `DuckDB` executor and its worker processes (EXD-1 to EXD-3).
//!
//! The engine is compiled into the binary at the version Menura pins, with the extensions of
//! EXD-2.4 only ([`EXPECTED_ENGINE_VERSION`], [`EXTENSIONS`]). It runs in worker processes, the
//! `accipiter-worker` binary, each with its own engine and one query at a time
//! ([`WorkerPool`], EXD-1.1, EXD-1.2), or inside the main process in single-process mode
//! ([`InProcessEngine`], EXD-1.6). A worker process receives only what EXD-1.3 lists
//! ([`WorkerQuery`]) through its standard streams, and results travel back as Arrow batches
//! (EXD-1.4). Each engine is prepared in the order of EXD-3.2 ([`Preparation`]).
//!
//! Attaching sources, binding parameters, limits during execution and the errors of the engine
//! (EXD-4 to EXD-6) are not here yet.

#![forbid(unsafe_code)]

mod channel;
mod engine;
mod failure;
mod in_process;
mod messages;
mod pool;
mod preparation;
mod process;
mod settings;
mod temporary;
mod worker;

pub use accipiter_ports::{
    Clock, DirectoryNotPrivate, MonotonicInstant, PrivateDirectoryCheck, UtcTimestamp,
};
pub use arrow::array::RecordBatch;
pub use engine::EXPECTED_ENGINE_VERSION;
pub use failure::{ExecutionError, ExecutorStartFailure};
pub use in_process::InProcessEngine;
pub use messages::{EffectiveLimits, WorkerQuery};
pub use pool::{PoolDeclaration, WorkerPool};
pub use preparation::{EXTENSIONS, LaneResources, Preparation};
pub use settings::{Deployment, ExecutorMode, ExecutorSettings, InProcessNotAllowed, Recycling};
pub use worker::{WorkerExit, serve};
