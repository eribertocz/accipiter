//! The compiler and the components of the discover functions, as the program wires them, over
//! the models of a test registry.

use std::num::NonZeroU64;
use std::sync::Arc;

use accipiter_catalog::{FieldQuestions, ManifestFreshness};
use accipiter_contracts::common::Door;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{DiscoverSettings, Installation, ModelVersions};
use accipiter_semantic::{LoadedModels, SemanticCompiler, SemanticDescriber, menura_version};

/// The compiler and the components of the discover functions, which share the loaded models.
pub fn compiling(versions: Arc<dyn ModelVersions>) -> (Arc<SemanticCompiler>, DiscoverComponents) {
    let loaded = Arc::new(LoadedModels::new());
    let compiler = Arc::new(SemanticCompiler::sharing(Arc::clone(&loaded)));
    let describer = Arc::new(SemanticDescriber::new(versions, loaded));
    let discover = DiscoverComponents {
        describer: Arc::clone(&describer) as _,
        sources: describer,
        values: Arc::new(FieldQuestions),
        freshness: Arc::new(ManifestFreshness),
        explainer: Arc::clone(&compiler) as _,
        installation: Installation {
            doors: vec![Door::Api],
            menura_version: menura_version().unwrap(),
            limits: serde_json::Map::new(),
            client_time_zone_allowed: true,
            max_session_seconds: NonZeroU64::new(86_400).unwrap(),
        },
        settings: DiscoverSettings::default(),
    };
    (compiler, discover)
}
