//! Stage 6: the lookup of a compiled request in the cache (REC-7), and the list of versions its
//! result would be stored with (CCH-2.4c).

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_ports::{
    AdoptedPublication, CachePartition, CachedResult, DataVersion, DataVersions, PlanVersions,
    ResultKey,
};

use super::super::DataComponents;
use super::super::admission::Admitted;
use super::super::timings::Stage;
use super::{Shareable, Sharing};

/// What stage 6 found for a request.
#[derive(Default)]
pub(in crate::query) struct LookedUp {
    /// What the request can share, if it can.
    pub(in crate::query) shareable: Option<Shareable>,
    /// Its stored result.
    pub(in crate::query) stored: Option<Arc<CachedResult>>,
}

/// What `started` can share, and its stored result if there is one. A plan that does not know the
/// versions of its data shares nothing and is not looked up (REC-7.2, REC-9.5).
pub(in crate::query) async fn look_up(
    components: &DataComponents,
    sharing: &Sharing,
    started: &Admitted,
) -> LookedUp {
    let (Some(cache), PlanVersions::Known { relations }) = (sharing.cache(), &started.versions)
    else {
        return LookedUp::default();
    };
    let facts = &started.plan.facts;
    let publication = &started.publication;
    let versions = relations
        .as_ref()
        .and_then(|also| versions(publication, &facts.tables_read, also));
    let shareable = Shareable {
        key: ResultKey {
            partition: CachePartition {
                dialect: facts.dialect.clone(),
                engine_version: started.executor.engine_version().to_owned(),
            },
            key: facts.cache_key.clone(),
        },
        publication: publication.manifest_id().clone(),
        versions,
    };
    let stored = if cache.is_on() {
        let timings = &started.received.timings;
        let _stage = timings.start(Stage::Cache, &components.clock);
        cache.pinned(publication);
        cache.find(&shareable.key).await
    } else {
        None
    };
    LookedUp {
        shareable: Some(shareable),
        stored,
    }
}

/// The versions of the relations `read` and of the relations `also` in `publication`; `None` when
/// one of them is not a table of its manifest or is a live table.
fn versions(
    publication: &AdoptedPublication,
    read: &BTreeSet<String>,
    also: &BTreeSet<String>,
) -> Option<DataVersions> {
    let manifest = publication.manifest()?;
    let relations: BTreeSet<String> = read.union(also).cloned().collect();
    let mut known = BTreeSet::new();
    let versions = manifest.tables_read(&relations).map(|table| {
        known.insert(table.physical.as_str());
        Some(DataVersion {
            table: table.name.clone(),
            token: table.version()?.to_owned(),
        })
    });
    let versions = versions.collect::<Option<DataVersions>>()?;
    (known.len() == relations.len()).then_some(versions)
}
