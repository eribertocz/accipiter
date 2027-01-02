//! The doors of `serve`, over the data request path and the result cache of the replica.

use std::sync::Arc;

use accipiter_core::{ClientLimits, QueryPath, RequestPath, SystemRandomness};
use accipiter_door_api::{DoorError, start};
use accipiter_door_mcp::{McpDoor, McpDoorSettings};
use accipiter_storage::PlatformDirectoryCheck;
use accipiter_storage::places::{LocalDeclaration, PlaceKind, StorageError};
use accipiter_storage::spool::LocalSpools;

use super::cache::CacheParts;
use super::data::{DataInputs, DataPath, data_components, receipt_key};
use super::stop::Serving;
use super::tls::Doors;
use super::{ServeFailure, tls};
use crate::process_log::{LineLevel, ProcessLog};

/// The doors over `first_stages` and the data components of `inputs`, whose clients take at most
/// `clients`, with what its stop closes.
pub(super) async fn start_door(
    doors: Doors,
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
        kept,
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
    let path = Arc::new(kept.serve(cache.serve(path, parts)));
    path.start_jobs();
    receipt_key::record(&receipts, |line| log.error_stream(LineLevel::Warn, line)).await;
    let door = start(doors.api, Arc::clone(&path))
        .await
        .map_err(|error| match error {
            DoorError::Tls(error) => tls::failure(error, ServeFailure::TlsCertificate),
            DoorError::Listen(_) => ServeFailure::Listen,
        })?;
    let mcp = match doors.mcp {
        Some(mcp) => Some(start_mcp(*mcp, doors.mcp_certificate, Arc::clone(&path)).await?),
        None => None,
    };
    Ok(Serving {
        door,
        mcp,
        path,
        workers,
        circuits,
        sealer,
        usage,
        quota,
    })
}

/// The MCP door of `settings` over `path`; `certificate` is the failure of a certificate that it
/// cannot use.
async fn start_mcp(
    settings: McpDoorSettings,
    certificate: ServeFailure,
    path: Arc<QueryPath>,
) -> Result<McpDoor, ServeFailure> {
    accipiter_door_mcp::start(settings, path)
        .await
        .map_err(|error| match error {
            accipiter_door_mcp::DoorError::Tls(error) => tls::failure(error, certificate),
            accipiter_door_mcp::DoorError::Listen(_) => ServeFailure::McpListen,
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
