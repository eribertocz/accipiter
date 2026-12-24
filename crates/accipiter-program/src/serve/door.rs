//! The door of `serve`, over the data request path and the result cache of the replica.

use std::sync::Arc;

use accipiter_core::{QueryPath, RequestPath};
use accipiter_door_api::{DoorError, DoorSwitch, start};

use super::cache::{CacheParts, replica_cache};
use super::data::{DataInputs, DataPath, data_components, receipt_key};
use super::stop::Serving;
use super::{ServeFailure, tls};
use crate::process_log::{LineLevel, ProcessLog};

/// The door over `first_stages` and the data components of `inputs`, with what its stop closes.
pub(super) async fn start_door(
    door: DoorSwitch,
    first_stages: Arc<RequestPath>,
    inputs: DataInputs<'_>,
) -> Result<Serving, ServeFailure> {
    let log = ProcessLog::new(inputs.clock.shared());
    let (cache, work) = (inputs.cache.clone(), inputs.places.work());
    let DataPath {
        components,
        workers,
        sealer,
        cache_key,
        usage,
        receipts,
    } = data_components(inputs).await?;
    let parts = CacheParts::new(&components, work, cache_key);
    let cache = replica_cache(&cache, parts);
    let path = Arc::new(QueryPath::new(first_stages, components).with_cache(cache));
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
        sealer,
        usage,
    })
}
