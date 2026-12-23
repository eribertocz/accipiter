//! What reads the active model for a request: the compiler and what the discover functions call
//! (ENG-2.2). They share the models already loaded (REC-6.5, DIS-2.5), so that a model is loaded
//! once for all of them.

use std::sync::Arc;

use accipiter_catalog::{
    FieldQuestions, KeptCatalogs, ManifestFreshness, SearchLimits, SearchSettings, UsageTables,
};
use accipiter_core::DiscoverComponents;
use accipiter_ports::{DiscoverSettings, Installation, ModelVersions};
use accipiter_semantic::{LoadedModels, SemanticCompiler, SemanticDescriber};

/// The compiler and the discover components over the registered model versions `versions`, with
/// what the capabilities state of the `installation` and `[discover]` (DIS-7.1, DIS-1.9).
/// The searches are ordered by `usage`.
#[must_use]
pub fn over_models(
    versions: Arc<dyn ModelVersions>,
    installation: Installation,
    settings: DiscoverSettings,
    usage: Arc<dyn UsageTables>,
) -> (Arc<SemanticCompiler>, DiscoverComponents) {
    let loaded = Arc::new(LoadedModels::new());
    let compiler = Arc::new(SemanticCompiler::sharing(Arc::clone(&loaded)));
    let describer = Arc::new(SemanticDescriber::new(versions, loaded));
    let search = SearchSettings {
        usage,
        limits: SearchLimits::of(&settings),
    };
    let discover = DiscoverComponents {
        describer: Arc::clone(&describer) as _,
        catalogs: Arc::new(KeptCatalogs::searched(search)),
        sources: describer,
        values: Arc::new(FieldQuestions),
        freshness: Arc::new(ManifestFreshness),
        explainer: Arc::clone(&compiler) as _,
        installation,
        settings,
    };
    (compiler, discover)
}
