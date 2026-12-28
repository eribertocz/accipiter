//! The time of the first page of the catalog over the generated model, whose targets OPS-7 gives:
//! with the model loaded and the catalog made for the request, with the catalog in memory, and
//! when the client already has it (DIS-2.3).

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use accipiter_catalog::KeptCatalogs;
use accipiter_ports::{
    CatalogKey, CatalogPage, CatalogPageRequest, CatalogView, Clock, DescribeAnswer,
    DescribeRequest, DescribedModel, KnownVersions, ModelDescriber, ModelDescription, ModelPrivacy,
    ModelRegistryError, ModelVersion, ModelVersions, PageLimit, PortFuture,
};
use accipiter_semantic::{LoadedModels, SemanticDescriber};

use crate::compilation::Workload;

/// How a measured request finds the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// The model is loaded and the catalog is not in memory.
    ModelOnly,
    /// The catalog is in memory.
    InMemory,
    /// The catalog is in memory and the client already has it.
    Known,
}

/// No registered version: the measured requests describe a model already read.
struct NoVersions;

impl ModelVersions for NoVersions {
    fn model_content<'a>(
        &'a self,
        _version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        Box::pin(async { Err(ModelRegistryError::NotFound) })
    }
}

/// The first page of the catalog for the identity and the model of a [`Workload`].
pub struct FirstPage<'a> {
    workload: &'a Workload,
    describer: Arc<SemanticDescriber>,
}

impl<'a> FirstPage<'a> {
    /// The first page over `workload`, whose model the first request loads.
    #[must_use]
    pub fn of(workload: &'a Workload) -> Self {
        let loaded = Arc::new(LoadedModels::new());
        Self {
            workload,
            describer: Arc::new(SemanticDescriber::new(Arc::new(NoVersions), loaded)),
        }
    }

    /// The body of the first page, in pages of the default size: what `catalogs` keeps, or else
    /// what it makes of the description. `None` when the model has no catalog.
    #[must_use]
    pub fn body(&self, catalogs: &KeptCatalogs, known: &KnownVersions) -> Option<Vec<u8>> {
        let key = CatalogKey {
            version: self.workload.model.version(),
            catalog: self.workload.publication.catalog(),
            identity: &self.workload.identity,
        };
        let catalog = if let Some(kept) = catalogs.kept(&key) {
            kept
        } else {
            let description = self.description()?;
            let marks = ready(self.describer.marks(key.version, key.catalog))?;
            catalogs.keep(&key, &description, &*marks.ok()?)?
        };
        let request = CatalogPageRequest {
            view: CatalogView::Full,
            limit: PageLimit::default(),
            cursor: None,
            known: known.clone(),
        };
        match catalog.page(None, &request).ok()? {
            CatalogPage::Page(page) => serde_json::to_vec(&page).ok(),
            CatalogPage::NotModified { .. } => Some(Vec::new()),
        }
    }

    /// No catalog in memory, over the models of this page.
    fn no_catalogs(&self) -> KeptCatalogs {
        KeptCatalogs::new(Arc::clone(&self.describer) as _)
    }

    /// What the identity may ask of the model; `None` when it is not described.
    fn description(&self) -> Option<ModelDescription> {
        let request = DescribeRequest {
            model: DescribedModel::Read(&self.workload.model),
            catalog: self.workload.publication.catalog(),
            identity: &self.workload.identity,
        };
        match ready(self.describer.describe(request))? {
            Ok(DescribeAnswer::Described(description)) => Some(description),
            _ => None,
        }
    }

    /// The time of each of `count` requests, one after the other, which find the catalog as
    /// `found` says. `None` when the model has no catalog.
    #[must_use]
    pub fn times(&self, clock: &dyn Clock, count: usize, found: Found) -> Option<Vec<Duration>> {
        let known = match found {
            Found::Known => KnownVersions::Any,
            Found::ModelOnly | Found::InMemory => KnownVersions::These(Vec::new()),
        };
        let shared = self.no_catalogs();
        // The model is loaded before any measured request.
        self.body(&shared, &known)?;
        (0..count)
            .map(|_| {
                let own = self.no_catalogs();
                let catalogs = if found == Found::ModelOnly {
                    &own
                } else {
                    &shared
                };
                let started = clock.now_monotonic();
                self.body(catalogs, &known)?;
                Some(clock.now_monotonic().duration_since(started))
            })
            .collect()
    }
}

/// The output of `future`, which waits for nothing here: the model is already read.
fn ready<F: Future>(future: F) -> Option<F::Output> {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::shape::Shape;

    #[test]
    fn ops_7_1_the_first_page_is_the_same_with_the_catalog_in_memory() {
        let shape = Shape {
            facts: 2,
            dimensions: 4,
            joins: 3,
            fields: 6,
            metrics: 60,
        };
        let workload = Workload::of(&shape).unwrap();
        let page = FirstPage::of(&workload);
        let catalogs = page.no_catalogs();
        let nothing = KnownVersions::These(Vec::new());
        let first = page.body(&catalogs, &nothing).unwrap();
        assert_eq!(page.body(&catalogs, &nothing).unwrap(), first);
        assert_eq!(page.body(&page.no_catalogs(), &nothing).unwrap(), first);
        assert_eq!(page.body(&catalogs, &KnownVersions::Any), Some(Vec::new()));
        let document: Value = serde_json::from_slice(&first).unwrap();
        assert_eq!(document["datasets"].as_array().unwrap().len(), 6);
        assert_eq!(document["metrics"].as_array().unwrap().len(), 94);
        assert!(document["next_cursor"].is_string());
    }
}
