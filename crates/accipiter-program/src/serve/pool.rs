//! The worker processes of the lane: the executor over them, their resources, and the list of time
//! zones that is read from one of them (EXD-3, SES-3.3).

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_core::Clock;
use accipiter_executor_duckdb::{
    ExecutorMode, LaneResources, PoolDeclaration, PoolExecutor, Publication, SecretText, SourceKeys,
    TimeZoneReading, WorkerPool, read_time_zone_names,
};
use accipiter_ports::{TimeZoneNames, TimeZonesUnavailable};
use accipiter_storage::PlatformDirectoryCheck;

use super::ServeFailure;
use super::data::DataInputs;
use super::time_zones::ReadOnceTimeZones;

/// The executor of the worker processes, if any, and their pool once it started, which `/readyz`
/// asks (API-9.2).
pub(super) type Executors = (Option<Arc<PoolExecutor>>, Option<Arc<WorkerPool>>);

/// The executor of the worker processes and its pool. With a publication adopted at start-up,
/// its processes start now, prepared for that publication, and `/readyz` asks them (API-9.2);
/// without one, they start at the first execution, so that a publication adopted later is served
/// (EXD-4.8, API-9.2a). Each request reads the adopted publication it pinned, whichever it is
/// (LIM-5.5). With the engine in the main process, which no executor of 0.3.0 offers, there is
/// none: data requests then answer `ACC_REC_NO_EXECUTOR`.
pub(super) fn executors(
    inputs: &DataInputs<'_>,
    clock: &Arc<dyn Clock>,
) -> Result<Executors, ServeFailure> {
    if inputs.executor.mode() != ExecutorMode::Workers {
        return Ok((None, None));
    }
    let sources = inputs.startup.sources.clone();
    let Some(offered) = inputs.publications.offered() else {
        let declaration = pool_declaration(inputs, BTreeSet::new());
        let directories = Arc::new(PlatformDirectoryCheck);
        let executor = PoolExecutor::deferred(
            declaration,
            directories,
            Arc::clone(clock),
            sources,
            Arc::new(NoTableKeys),
        );
        return Ok((Some(Arc::new(executor)), None));
    };
    let locations = Publication::from_manifest(offered.manifest_id.as_str(), &offered.manifest())
        .readable_locations();
    let declaration = pool_declaration(inputs, locations);
    let pool = WorkerPool::start(declaration, &PlatformDirectoryCheck, Arc::clone(clock))
        .map(Arc::new)
        .map_err(|_| ServeFailure::WorkersUnavailable)?;
    let executor = PoolExecutor::new(Arc::clone(&pool), sources, Arc::new(NoTableKeys));
    Ok((Some(Arc::new(executor)), Some(pool)))
}

/// The declaration of the worker processes of the lane, prepared for `locations` (EXD-3.1,
/// EXD-3.2).
fn pool_declaration(inputs: &DataInputs<'_>, locations: BTreeSet<String>) -> PoolDeclaration {
    PoolDeclaration {
        program: inputs.worker.clone(),
        workers: inputs.startup.workers,
        resources: lane_resources(inputs),
        temporary_root: inputs.startup.storage.local_temporary.path.clone(),
        source_locations: locations.into_iter().collect(),
        recycling: inputs.executor.recycling(),
        cancel_grace: inputs.executor.cancel_grace(),
    }
}

/// The resources of one worker process of the lane (EXD-3.1).
fn lane_resources(inputs: &DataInputs<'_>) -> LaneResources {
    LaneResources::new(
        inputs.limits.worker_memory.bytes(),
        inputs.startup.worker_threads,
        inputs.limits.worker_temp.bytes(),
    )
}

/// The list of time zones, read once now from a worker process with the resources and the
/// timeout of the lane, and again at each opening while no read has succeeded (SES-3.3).
pub(super) async fn time_zones(
    inputs: &DataInputs<'_>,
    clock: &Arc<dyn Clock>,
) -> Arc<dyn TimeZoneNames> {
    let reading = TimeZoneReading {
        program: inputs.worker.clone(),
        resources: lane_resources(inputs),
        temporary_root: inputs.startup.storage.local_temporary.path.clone(),
        timeout: inputs.limits.timeout,
    };
    let clock = Arc::clone(clock);
    let read = move || {
        read_time_zone_names(&reading, &PlatformDirectoryCheck, &clock)
            .map_err(|_| TimeZonesUnavailable)
    };
    Arc::new(ReadOnceTimeZones::start(Arc::new(read)).await)
}

/// No key of an encrypted table: 0.3.0 declares none, so an encrypted table is a source that
/// cannot be read (EXD-4.13).
#[derive(Debug)]
struct NoTableKeys;

impl SourceKeys for NoTableKeys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        None
    }
}
