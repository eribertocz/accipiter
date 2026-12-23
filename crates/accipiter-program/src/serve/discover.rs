//! What reads the active model for a request: the compiler and what the discover functions
//! call. They share the models already loaded (REC-6.5, DIS-2.5), so that a model is loaded once
//! for both.

use std::sync::Arc;

use accipiter_catalog::KeptCatalogs;
use accipiter_core::DiscoverComponents;
use accipiter_core::interfaces::Compiler;
use accipiter_ports::ModelVersions;
use accipiter_semantic::{LoadedModels, SemanticCompiler, SemanticDescriber};

/// The compiler and the discover components over the registered model versions `versions`.
#[must_use]
pub fn over_models(versions: Arc<dyn ModelVersions>) -> (Arc<dyn Compiler>, DiscoverComponents) {
    let loaded = Arc::new(LoadedModels::new());
    let discover = DiscoverComponents {
        describer: Arc::new(SemanticDescriber::new(versions, Arc::clone(&loaded))),
        catalogs: Arc::new(KeptCatalogs::new()),
    };
    (Arc::new(SemanticCompiler::sharing(loaded)), discover)
}
