//! The relations that back each dataset of a model (DIS-6.5).

use std::sync::Arc;

use accipiter_ports::{ActiveModel, CatalogDocuments, DatasetSources, ModelSources, PortFuture};

use crate::SemanticDescriber;

impl ModelSources for SemanticDescriber {
    fn sources<'a>(
        &'a self,
        model: &'a ActiveModel,
        catalog: &'a CatalogDocuments,
    ) -> PortFuture<'a, Option<Arc<[DatasetSources]>>> {
        Box::pin(async move {
            let loaded = self.loaded().active_awaited(model, catalog).await?;
            let inputs = loaded.inputs_awaited().await?;
            Some(Arc::clone(&inputs.datasets))
        })
    }
}
