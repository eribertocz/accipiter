//! The result cache of the replica, as `[cache]` declares it (CCH-1.7, CCH-11.1).

use std::sync::Arc;

use accipiter_cache::ReplicaCache;
use accipiter_core::Clock;
use accipiter_core::interfaces::ResultCache;
use accipiter_storage::secrets::SecretReader;

use super::ServeFailure;
use super::keys::{CACHE_ENCRYPTION_KEY, ReadKeys};
use super::secrets::failure;
use crate::configuration::CacheConfiguration;

/// The cache of `configuration`. Without one, the same component still gathers the results that
/// identical requests share, and stores nothing (REC-9, CCH-1.7).
pub(super) fn replica_cache(
    configuration: &CacheConfiguration,
    clock: &Arc<dyn Clock>,
) -> Arc<dyn ResultCache> {
    let clock = Arc::clone(clock);
    Arc::new(match configuration.memory {
        Some(sizes) => ReplicaCache::new(sizes, clock),
        None => ReplicaCache::off(clock),
    })
}

/// Checks that the key of the shared tier, if there is one, is an encryption key unlike every
/// other read before (OPS-4.3a).
///
/// # Errors
///
/// [`ServeFailure`] when the key cannot be read or is a key read before.
pub(super) fn check_shared_key(
    configuration: &CacheConfiguration,
    secrets: &SecretReader,
    keys: &mut ReadKeys,
) -> Result<(), ServeFailure> {
    let Some(name) = &configuration.shared_key else {
        return Ok(());
    };
    let key = secrets
        .encryption_key(name)
        .map_err(|error| failure(&error))?;
    keys.encryption(CACHE_ENCRYPTION_KEY, key.fingerprint())
}
