//! The compiler and the components of the discover functions, wired by the code of the program,
//! over the models of a test registry.

#[path = "../../src/serve/discover.rs"]
mod wiring;

use std::num::NonZeroU64;
use std::sync::Arc;

use accipiter_catalog::SearchSettings;
use accipiter_contracts::common::Door;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{DiscoverSettings, Installation, ModelVersions};
use accipiter_semantic::{SemanticCompiler, menura_version};

/// The compiler and the components of the discover functions, which share the loaded models.
pub fn over_models(
    versions: Arc<dyn ModelVersions>,
) -> (Arc<SemanticCompiler>, DiscoverComponents) {
    let installation = Installation {
        doors: vec![Door::Api],
        menura_version: menura_version().unwrap(),
        limits: serde_json::Map::new(),
        client_time_zone_allowed: true,
        max_session_seconds: NonZeroU64::new(86_400).unwrap(),
    };
    let usage = SearchSettings::default().usage;
    wiring::over_models(versions, installation, DiscoverSettings::default(), usage)
}
