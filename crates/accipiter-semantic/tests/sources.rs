//! The relations that back each dataset, through the real compiler over the conformance models of
//! Menura (DIS-6.5).

#![cfg(test)]

mod common;

use std::sync::Arc;

use accipiter_ports::{
    ActiveModel, CatalogDocuments, ModelRegistryError, ModelSources, ModelVersion, ModelVersions,
    PortFuture, UtcTimestamp,
};
use accipiter_semantic::SemanticDescriber;
use common::block_on;

/// Relations of the models without a registry behind them.
struct NoVersions;

impl ModelVersions for NoVersions {
    fn model_content<'a>(
        &'a self,
        _version: &'a ModelVersion,
    ) -> PortFuture<'a, Result<Vec<u8>, ModelRegistryError>> {
        Box::pin(async { Err(ModelRegistryError::NotFound) })
    }
}

fn active(content: Vec<u8>) -> ActiveModel {
    let version = ModelVersion::new(&"a".repeat(64)).unwrap();
    ActiveModel::new(version, UtcTimestamp::from_unix_nanoseconds(0), content)
}

#[test]
fn dis_6_5_a_dataset_is_backed_by_its_relation_and_those_its_row_rules_read() {
    const MODEL: &str = "multi-propagation";
    let (Some(model), Some(schema)) = (
        common::model(MODEL),
        common::file(MODEL, "catalog-schema.json"),
    ) else {
        return;
    };
    let describer = SemanticDescriber::new(Arc::new(NoVersions), Arc::default());
    let catalog = CatalogDocuments::new(schema, b"{}".to_vec());
    let sources = block_on(describer.sources(&active(model), &catalog)).unwrap();
    let of = |dataset: &str| {
        let found = sources.iter().find(|entry| entry.dataset == dataset);
        found.unwrap_or_else(|| panic!("{dataset}")).sources.clone()
    };
    assert_eq!(of("STORES"), ["shop.stores"]);
    // The policy of the stores decides which customers a user sees.
    assert_eq!(of("CUSTOMERS"), ["shop.customers", "shop.stores"]);
}

#[test]
fn dis_6_5_a_model_that_cannot_be_read_has_no_sources() {
    let describer = SemanticDescriber::new(Arc::new(NoVersions), Arc::default());
    let catalog = CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec());
    let model = active(b"no model".to_vec());
    assert!(block_on(describer.sources(&model, &catalog)).is_none());
}
