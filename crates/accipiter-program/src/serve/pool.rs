//! The worker processes of each lane: the executors over them, their resources, their readiness, and
//! the list of time zones that is read from one of them (EXD-3, LIM-2.5, SES-3.3).

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::Arc;

use accipiter_core::Clock;
use accipiter_executor_duckdb::{
    ExecutorMode, ExtensionRoot, LaneResources, PoolDeclaration, PoolExecutor, Publication,
    SecretText, SourceKeys, TimeZoneReading, WorkerPool, read_time_zone_names,
};
use accipiter_limits::LaneSettings;
use accipiter_ports::{Lane, PortFuture, ReadinessProbe, TimeZoneNames, TimeZonesUnavailable};
use accipiter_storage::PlatformDirectoryCheck;

use super::ServeFailure;
use super::data::DataInputs;
use super::time_zones::ReadOnceTimeZones;

/// The executors over the worker processes, one for each lane, and what `/readyz` asks of the
/// processes that started (API-9.2).
#[derive(Default)]
pub(super) struct Executors {
    /// The executors, in the order of LIM-2.1.
    pub lanes: Vec<Arc<PoolExecutor>>,
    /// The readiness of the processes; `None` when none started yet.
    pub ready: Option<Arc<dyn ReadinessProbe>>,
}

/// The executor of the worker processes of each lane that something can use (LIM-2.5a). With a
/// publication adopted at start-up, their processes start now, prepared for that publication, and
/// `/readyz` asks them (API-9.2); without one, those of a lane start at its first execution, so
/// that a publication adopted later is served (EXD-4.8, API-9.2a). Each request reads the adopted
/// publication it pinned, whichever it is (SES-6.5). With the engine in the main process, which no
/// executor offers, there is none: data requests then answer `ACC_REC_NO_EXECUTOR`.
pub(super) fn executors(
    inputs: &DataInputs<'_>,
    clock: &Arc<dyn Clock>,
) -> Result<Executors, ServeFailure> {
    if inputs.executor.mode() != ExecutorMode::Workers {
        return Ok(Executors::default());
    }
    let extensions = Arc::new(ExtensionRoot::default());
    let lanes = inputs.limits.lanes.iter();
    let Some(offered) = inputs.publications.offered() else {
        let deferred = |(lane, settings): &(Lane, LaneSettings)| {
            Arc::new(PoolExecutor::deferred(
                lane.clone(),
                pool_declaration(inputs, settings, BTreeSet::new()),
                Arc::new(PlatformDirectoryCheck),
                Arc::clone(&extensions),
                Arc::clone(clock),
                inputs.startup.sources.clone(),
                Arc::new(NoTableKeys),
            ))
        };
        return Ok(Executors {
            lanes: lanes.map(deferred).collect(),
            ready: None,
        });
    };
    let locations = Publication::from_manifest(offered.manifest_id.as_str(), &offered.manifest())
        .readable_locations();
    let mut pools: Vec<(Lane, Arc<WorkerPool>)> = Vec::new();
    for (lane, settings) in lanes {
        let declaration = pool_declaration(inputs, settings, locations.clone());
        let directories = &PlatformDirectoryCheck;
        let clock = Arc::clone(clock);
        let started =
            WorkerPool::start_in(lane.clone(), declaration, directories, &extensions, clock);
        let Ok(pool) = started else {
            for (_, started) in pools {
                started.stop();
            }
            return Err(ServeFailure::WorkersUnavailable);
        };
        pools.push((lane.clone(), Arc::new(pool)));
    }
    let over = |(lane, pool): &(Lane, Arc<WorkerPool>)| {
        let sources = inputs.startup.sources.clone();
        let executor = PoolExecutor::new(Arc::clone(pool), sources, Arc::new(NoTableKeys));
        Arc::new(executor.of_lane(lane.clone()))
    };
    Ok(Executors {
        lanes: pools.iter().map(over).collect(),
        ready: Some(Arc::new(AnyWorker(
            pools.into_iter().map(|(_, pool)| pool).collect(),
        ))),
    })
}

/// The worker processes of every lane as one dependency of `/readyz`: at least one of them is ready
/// (API-9.2).
struct AnyWorker(Vec<Arc<WorkerPool>>);

impl ReadinessProbe for AnyWorker {
    fn is_available(&self) -> PortFuture<'_, bool> {
        Box::pin(async {
            for pool in &self.0 {
                if pool.is_available().await {
                    return true;
                }
            }
            false
        })
    }
}

/// The declaration of the worker processes of a lane of `settings`, prepared for `locations`
/// (EXD-3.1, EXD-3.2, LIM-2.4).
fn pool_declaration(
    inputs: &DataInputs<'_>,
    settings: &LaneSettings,
    locations: BTreeSet<String>,
) -> PoolDeclaration {
    let workers = usize::try_from(settings.workers.get()).unwrap_or(usize::MAX);
    PoolDeclaration {
        program: inputs.worker.clone(),
        workers: NonZeroUsize::new(workers).unwrap_or(NonZeroUsize::MIN),
        resources: lane_resources(settings),
        temporary_root: inputs.startup.storage.local_temporary.path.clone(),
        source_locations: locations.into_iter().collect(),
        recycling: inputs.executor.recycling(),
        cancel_grace: inputs.executor.cancel_grace(),
    }
}

/// The resources of one worker process of a lane (EXD-3.1).
fn lane_resources(settings: &LaneSettings) -> LaneResources {
    LaneResources::new(
        settings.limits.worker_memory.bytes(),
        settings.worker_threads,
        settings.limits.worker_temp.bytes(),
    )
}

/// The list of time zones, read once now from a worker process with the resources and the
/// timeout of the first lane, `screen`, and again at each opening while no read has succeeded
/// (SES-3.3).
pub(super) async fn time_zones(
    inputs: &DataInputs<'_>,
    clock: &Arc<dyn Clock>,
) -> Arc<dyn TimeZoneNames> {
    let Some((_, screen)) = inputs.limits.lanes.first() else {
        return Arc::new(NoWorker);
    };
    let reading = TimeZoneReading {
        program: inputs.worker.clone(),
        resources: lane_resources(screen),
        temporary_root: inputs.startup.storage.local_temporary.path.clone(),
        timeout: screen.limits.timeout,
    };
    let clock = Arc::clone(clock);
    let read = move || {
        read_time_zone_names(&reading, &PlatformDirectoryCheck, &clock)
            .map_err(|_| TimeZonesUnavailable)
    };
    Arc::new(ReadOnceTimeZones::start(Arc::new(read)).await)
}

/// The list of time zones of a replica without a lane, which no configuration gives.
struct NoWorker;

impl TimeZoneNames for NoWorker {
    fn names(&self) -> PortFuture<'_, Result<BTreeSet<String>, TimeZonesUnavailable>> {
        Box::pin(async { Err(TimeZonesUnavailable) })
    }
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
