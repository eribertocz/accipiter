//! The door of `serve`, over the data request path and the result cache of the replica.

use std::sync::Arc;

use accipiter_core::{ClientLimits, QueryPath, RequestPath, SystemRandomness};
use accipiter_door_api::{DoorError, DoorSwitch, start};
use accipiter_storage::PlatformDirectoryCheck;
use accipiter_storage::places::{LocalDeclaration, PlaceKind, StorageError};
use accipiter_storage::spool::LocalSpools;

use super::cache::CacheParts;
use super::data::{DataInputs, DataPath, data_components, receipt_key};
use super::stop::Serving;
use super::{ServeFailure, tls};
use crate::process_log::{LineLevel, ProcessLog};

/// The door over `first_stages` and the data components of `inputs`, whose clients take at most
/// `clients`, with what its stop closes.
pub(super) async fn start_door(
    door: DoorSwitch,
    first_stages: Arc<RequestPath>,
    inputs: DataInputs<'_>,
    clients: ClientLimits,
) -> Result<Serving, ServeFailure> {
    let log = ProcessLog::new(inputs.clock.shared());
    let work = inputs.places.work();
    let local = &inputs.startup.storage.local_temporary;
    let DataPath {
        components,
        cache,
        workers,
        circuits,
        sealer,
        cache_key,
        usage,
        quota,
        receipts,
    } = data_components(inputs).await?;
    let spools = spools(local)?;
    let parts = CacheParts::new(&components, work, cache_key);
    let path = QueryPath::new(first_stages, components)
        .with_spools(Arc::new(spools))
        .with_client_limits(clients);
    let path = Arc::new(cache.serve(path, parts));
    receipt_key::record(&receipts, |line| log.error_stream(LineLevel::Warn, line)).await;
    let door = start(door, Arc::clone(&path))
        .await
        .map_err(|error| match error {
            DoorError::Tls(error) => tls::failure(error),
            DoorError::Listen(_) => ServeFailure::Listen,
        })?;
    Ok(Serving {
        door,
        path,
        workers,
        circuits,
        sealer,
        usage,
        quota,
    })
}

/// The spools of this process in `local`, once those that ended processes left are deleted
/// (LIM-7.2a).
fn spools(local: &LocalDeclaration) -> Result<LocalSpools, ServeFailure> {
    LocalSpools::prepare(
        &local.path,
        std::process::id(),
        local.max_bytes.bytes(),
        Arc::new(SystemRandomness::new()),
        &PlatformDirectoryCheck,
    )
    .map_err(|_| {
        let place = PlaceKind::LocalTemporary;
        StorageError::Unavailable { place }.into()
    })
}
