//! What reads the active model for a request: the compiler and what the discover functions call
//! (ENG-2.2). They share the models already loaded (REC-6.5, DIS-2.5), so that a model is loaded
//! once for all of them.

use std::sync::Arc;

use accipiter_catalog::{
    FieldQuestions, KeptCatalogs, ManifestFreshness, SearchLimits, SearchSettings, UsageTables,
    ValueFieldServices, ValueFields,
};
use accipiter_core::DiscoverComponents;
use accipiter_ports::{
    ActiveModels, AuditTrail, CurrentPublication, DiscoverSettings, Installation, ModelVersions,
};
use accipiter_semantic::{LoadedModels, SemanticCompiler, SemanticDescriber};

/// What the discover functions read of the rest of the replica.
pub struct DiscoverSources {
    /// The registered model versions.
    pub versions: Arc<dyn ModelVersions>,
    /// The active model.
    pub models: Arc<dyn ActiveModels>,
    /// The publication offered.
    pub publication: Arc<dyn CurrentPublication>,
    /// The audit log, for the alarms of the fields searched by value.
    pub audit: Arc<dyn AuditTrail>,
    /// The usage that orders the results of a search (DIS-4.4).
    pub usage: Arc<dyn UsageTables>,
}

/// The compiler and the discover components over `sources`, with what the capabilities state of
/// the `installation` and `[discover]` (DIS-7.1, DIS-1.9); and the fields searched by value,
/// whose alarms the program follows in the background.
#[must_use]
pub fn model_readers(
    sources: DiscoverSources,
    installation: Installation,
    settings: DiscoverSettings,
) -> (Arc<SemanticCompiler>, DiscoverComponents, Arc<ValueFields>) {
    let loaded = Arc::new(LoadedModels::new());
    let compiler = Arc::new(SemanticCompiler::sharing(Arc::clone(&loaded)));
    let describer = Arc::new(SemanticDescriber::new(sources.versions, loaded));
    let search = SearchSettings {
        usage: sources.usage,
        limits: SearchLimits::of(&settings),
    };
    let services = ValueFieldServices {
        models: sources.models,
        publication: sources.publication,
        privacy: Arc::clone(&compiler) as _,
        audit: sources.audit,
    };
    let value_fields = Arc::new(ValueFields::new(&settings, services));
    let discover = DiscoverComponents {
        describer: Arc::clone(&describer) as _,
        catalogs: Arc::new(KeptCatalogs::searched(search, Arc::clone(&describer) as _)),
        sources: describer,
        value_searches: Arc::clone(&value_fields) as _,
        values: Arc::new(FieldQuestions),
        freshness: Arc::new(ManifestFreshness),
        explainer: Arc::clone(&compiler) as _,
        installation,
        settings,
    };
    (compiler, discover, value_fields)
}
