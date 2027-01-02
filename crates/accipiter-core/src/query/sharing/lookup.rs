//! Stage 6: the lookup of a compiled request in the cache (REC-7), and the list of versions its
//! result would be stored with (CCH-2.4c).

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_ports::{
    AdoptedPublication, CachePartition, CachedResult, PlanVersions, PublishedTable, ReadVersions,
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
/// versions of its data is not looked up, and is shared only with the requests of its
/// idempotency key (REC-7.2, REC-9.5, REC-10.3a).
pub(in crate::query) async fn look_up(
    components: &DataComponents,
    sharing: &Sharing,
    started: &Admitted,
) -> LookedUp {
    let Some(cache) = sharing.cache() else {
        return LookedUp::default();
    };
    let facts = &started.plan.facts;
    let publication = &started.publication;
    let of = |key, versions| Shareable {
        key: ResultKey {
            partition: CachePartition {
                dialect: facts.dialect.clone(),
                engine_version: started.executor.engine_version().to_owned(),
            },
            key,
        },
        publication: publication.manifest_id().clone(),
        versions,
    };
    let PlanVersions::Known { relations } = &started.versions else {
        // Only the requests with its idempotency key share it, while it runs (REC-10.3a).
        let keyed = started.question.shared_as();
        let keyed = keyed.map(|name| format!("{name}{}", facts.cache_key));
        return LookedUp {
            shareable: keyed.map(|key| of(key, ReadVersions::default())),
            stored: None,
        };
    };
    let versions = versions(publication, &facts.tables_read, relations.as_ref());
    let shareable = of(facts.cache_key.clone(), versions);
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

/// The versions of the relations `read` and of the relations `also` in `publication`. They are not
/// all when `also` is not known, and when one of the relations is not a table of the manifest or
/// is a live table.
fn versions(
    publication: &AdoptedPublication,
    read: &BTreeSet<String>,
    also: Option<&BTreeSet<String>>,
) -> ReadVersions {
    let Some(manifest) = publication.manifest() else {
        return ReadVersions::default();
    };
    let relations: BTreeSet<String> = read
        .iter()
        .chain(also.into_iter().flatten())
        .cloned()
        .collect();
    let tables: Vec<&PublishedTable> = manifest.tables_read(&relations).collect();
    let named: BTreeSet<&str> = tables.iter().map(|table| table.name.as_str()).collect();
    let versions = tables.iter().map(|table| table.data_version());
    let is_whole = versions.clone().all(|version| version.is_some());
    ReadVersions {
        known: versions.flatten().collect(),
        complete: also.is_some() && is_whole && named.len() == relations.len(),
    }
}
