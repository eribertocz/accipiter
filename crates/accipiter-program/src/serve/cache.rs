//! The result cache of the replica, as `[cache]` declares it (CCH-1.7, CCH-11.1).

use std::sync::Arc;
use std::time::Duration;

use accipiter_cache::{CacheKeeper, NoPublications, ReplicaCache};
use accipiter_core::{Clock, QueryPath};
use accipiter_ports::{PublicationVersions, WithdrawalWatch};
use accipiter_session::MergusVersions;
use accipiter_storage::places::Place;
use accipiter_storage::secrets::SecretReader;

use super::ServeFailure;
use super::keys::{CACHE_ENCRYPTION_KEY, ReadKeys};
use super::publication::AdoptionSource;
use super::secrets::failure;
use crate::configuration::CacheConfiguration;

/// The cache of the replica, and what tells it of the purges and of the withdrawn publications.
pub(super) struct KeptCache {
    cache: Arc<ReplicaCache>,
    keeper: Arc<CacheKeeper<&'static Place>>,
}

impl KeptCache {
    /// The cache of `configuration`. Without one, the same component still gathers the results
    /// that identical requests share, and stores nothing (REC-9, CCH-1.7). The marks of the
    /// purges are in the durable place `durable` and the withdrawn publications in the catalog of
    /// `source`; both are read with the pointer, every `interval`.
    pub(super) fn new(
        configuration: &CacheConfiguration,
        durable: &'static Place,
        source: Option<&AdoptionSource>,
        interval: Duration,
        clock: &Arc<dyn Clock>,
    ) -> Self {
        let sizes = configuration.memory;
        let cache = ReplicaCache::told_every(interval, sizes, Arc::clone(clock));
        let cache = Arc::new(cache);
        let publications: Arc<dyn PublicationVersions> = match source {
            Some(source) => {
                let environment = source.environment.clone();
                Arc::new(MergusVersions::new(source.catalog, environment))
            }
            None => Arc::new(NoPublications),
        };
        let (kept, clock) = (Arc::clone(&cache), Arc::clone(clock));
        let keeper = CacheKeeper::new(kept, durable, publications, interval, clock);
        Self {
            cache,
            keeper: Arc::new(keeper),
        }
    }

    /// What the adoption tells of each read of the pointer.
    pub(super) fn watch(&self) -> Arc<dyn WithdrawalWatch> {
        Arc::clone(&self.keeper) as _
    }

    /// `path` with this cache and its administration.
    pub(super) fn serve(self, path: QueryPath) -> QueryPath {
        path.with_cache(self.cache)
            .with_cache_administration(self.keeper)
    }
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
