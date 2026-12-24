//! The first adoption of `serve`, and the watch it leaves in the background (SES-6.1, SES-6.2).

use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::AuditLog;
use accipiter_core::Clock;
use accipiter_core::interfaces::{ActiveModels, AuditTrail};
use accipiter_semantic::DurableModelRegistry;
use accipiter_session::{AdoptionList, Publications};
use accipiter_storage::places::Place;

use super::super::cache::KeptCache;
use super::super::clock::ReplicaClock;
use super::super::data::DataInputs;
use super::{Adopter, AdoptionServices, AdoptionSource, Catalog};

/// Adopts the publication `source` names at start-up, then watches its pointer in the
/// background every `interval` (SES-6.1, SES-6.2). The list of adoptions is kept in the durable
/// place `durable` (SES-6.6). The catalog is returned, so that the sessions read the adopted
/// publications from it too (SES-4.1); without a source, it is a catalog that cannot be reached,
/// and nothing is adopted.
async fn adopt(
    durable: &'static Place,
    source: Option<AdoptionSource>,
    publications: &Arc<Publications>,
    interval: Duration,
    services: AdoptionServices,
) -> &'static Catalog {
    let Some(source) = source else {
        return Box::leak(Box::new(Catalog::Unreachable));
    };
    let catalog = source.catalog;
    let list = AdoptionList::new(durable, catalog, source.environment);
    let adopter = Arc::new(Adopter::new(
        list,
        Arc::clone(publications),
        interval,
        services,
    ));
    adopter.read().await;
    adopter.watch();
    catalog
}

/// The cache of `inputs`, and the catalog of its publications, adopted as [`adopt`] does over the
/// durable place. The marks of the purges are read in a task of their own from now on (CCH-7.4b).
pub(in crate::serve) async fn adopted_with_cache(
    inputs: &mut DataInputs<'_>,
    registry: &Arc<DurableModelRegistry<&'static Place>>,
    audit: &Arc<AuditLog<&'static Place, ReplicaClock>>,
    clock: &Arc<dyn Clock>,
) -> (KeptCache, &'static Catalog) {
    let cache = replica_cache(inputs, clock);
    cache.purges(inputs.poll_interval, clock).watch();
    let services = adoption_services(registry, audit, &cache, clock);
    let adoption = inputs.adoption.take();
    let catalog = adopt(
        inputs.places.durable(),
        adoption,
        &inputs.publications,
        inputs.poll_interval,
        services,
    );
    (cache, catalog.await)
}

/// The cache of `inputs`, before the first adoption, which tells it of the withdrawn publications
/// (CCH-6.3).
fn replica_cache(inputs: &DataInputs<'_>, clock: &Arc<dyn Clock>) -> KeptCache {
    KeptCache::new(
        &inputs.cache,
        inputs.places.durable(),
        inputs.adoption.as_ref(),
        inputs.poll_interval,
        clock,
    )
}

/// What the adoption of a publication calls: the active model, validated against it, the audit
/// log, the cache and the clock (SES-6.2, SES-6.4, SES-6.8).
fn adoption_services(
    registry: &Arc<DurableModelRegistry<&'static Place>>,
    audit: &Arc<AuditLog<&'static Place, ReplicaClock>>,
    cache: &KeptCache,
    clock: &Arc<dyn Clock>,
) -> AdoptionServices {
    AdoptionServices {
        models: Arc::clone(registry) as Arc<dyn ActiveModels>,
        audit: Arc::clone(audit) as Arc<dyn AuditTrail>,
        cache: cache.watch(),
        clock: Arc::clone(clock),
    }
}
