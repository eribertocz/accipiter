//! The first adoption of `serve`, and the watch it leaves in the background (SES-6.1, SES-6.2).

use std::sync::Arc;

use accipiter_session::{AdoptionList, Publications};
use accipiter_storage::places::Place;

use super::{Adopter, AdoptionServices, AdoptionSource, Catalog};

/// Adopts the publication `source` names at start-up, then watches its pointer in the
/// background (SES-6.1, SES-6.2). The list of adoptions is kept in the durable place `durable`
/// (SES-6.6). The catalog is kept for as long as the program serves, and returned, so that the
/// sessions read the adopted publications from it too (SES-4.1); without a source, it is a
/// catalog that cannot be reached, and nothing is adopted.
pub async fn adopt(
    durable: &'static Place,
    source: Option<AdoptionSource>,
    publications: &Arc<Publications>,
    services: AdoptionServices,
) -> &'static Catalog {
    let Some(source) = source else {
        return Box::leak(Box::new(Catalog::Unreachable));
    };
    let catalog: &'static Catalog = Box::leak(Box::new(source.catalog));
    let list = AdoptionList::new(durable, catalog, source.environment);
    let adopter = Arc::new(Adopter::new(
        list,
        Arc::clone(publications),
        source.interval,
        services,
    ));
    adopter.read().await;
    adopter.watch();
    catalog
}
