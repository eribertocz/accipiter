//! The compiler and the components of the discover functions, wired by the code of the program,
//! over the models of a test registry.

#[path = "../../src/serve/discover.rs"]
mod wiring;

use std::num::NonZeroU64;
use std::sync::Arc;

use accipiter_catalog::ValueFields;
use accipiter_contracts::common::Door;
use accipiter_core::DiscoverComponents;
use accipiter_ports::{DiscoverSettings, Installation};
use accipiter_semantic::{SemanticCompiler, menura_version};

pub use wiring::DiscoverSources;

/// The compiler, the components of the discover functions and the fields searched by value over
/// `sources`, with `settings`.
pub fn over(
    sources: DiscoverSources,
    settings: DiscoverSettings,
) -> (Arc<SemanticCompiler>, DiscoverComponents, Arc<ValueFields>) {
    let installation = Installation {
        doors: vec![Door::Api],
        menura_version: menura_version().unwrap(),
        limits: serde_json::Map::new(),
        client_time_zone_allowed: true,
        max_session_seconds: NonZeroU64::new(86_400).unwrap(),
    };
    wiring::model_readers(sources, installation, settings)
}
