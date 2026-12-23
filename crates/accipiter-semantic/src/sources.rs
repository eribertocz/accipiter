//! The relations that back each dataset of a model, from Menura's `dependencies` (DIS-6.5).

use accipiter_ports::{ActiveModel, CatalogDocuments, DatasetSources, ModelSources};
use menura_core::dependencies;

use crate::SemanticDescriber;

/// The prefix of the `object` of a dataset in Menura's `dependencies` (DEP-2).
const DATASET: &str = "dataset:";

impl ModelSources for SemanticDescriber {
    fn sources(
        &self,
        model: &ActiveModel,
        catalog: &CatalogDocuments,
    ) -> Option<Vec<DatasetSources>> {
        let document = dependencies(&self.loaded().active(model, catalog)?).ok()?;
        let datasets = document.datasets.into_iter().filter_map(|entry| {
            Some(DatasetSources {
                dataset: entry.object.strip_prefix(DATASET)?.to_owned(),
                sources: entry.sources.unwrap_or_default(),
            })
        });
        Some(datasets.collect())
    }
}
