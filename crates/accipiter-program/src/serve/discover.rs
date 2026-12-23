//! The components only the discover functions call, wired into the core (ENG-2.2): the catalog
//! of the caller and its explanations from the compiler, the question of the values of a field
//! and the freshness from the catalog component, and what the capabilities state of the
//! configuration in force (DIS-5 to DIS-8).

use std::num::NonZeroU64;
use std::sync::Arc;

use accipiter_catalog::{FieldQuestions, ManifestFreshness};
use accipiter_contracts::common::Door;
use accipiter_core::DiscoverComponents;
use accipiter_door_api::DoorSwitch;
use accipiter_limits::LaneLimits;
use accipiter_ports::{DiscoverSettings, Installation, ModelVersions};
use accipiter_semantic::{
    DurableModelRegistry, LoadedModels, SemanticCompiler, SemanticDescriber, menura_version,
};
use accipiter_storage::places::Place;
use serde_json::{Map, Value};

use super::data::DataInputs;
use crate::configuration::SessionConfiguration;

/// What the discover functions take from the configuration.
pub struct DiscoverInputs {
    /// `[discover]` (DIS-1.9).
    pub settings: DiscoverSettings,
    /// The doors that are turned on (DIS-7.1a).
    pub doors: Vec<Door>,
}

impl DiscoverInputs {
    /// The settings of `[discover]` and the doors that are turned on.
    pub const fn new(settings: DiscoverSettings, doors: Vec<Door>) -> Self {
        Self { settings, doors }
    }
}

/// The doors that are turned on, of those this version serves: the API door.
pub fn doors_on(api: &DoorSwitch) -> Vec<Door> {
    match api {
        DoorSwitch::On(_) => vec![Door::Api],
        DoorSwitch::Off => Vec::new(),
    }
}

/// What the capabilities state of the configuration in force (DIS-7.1).
fn installation(
    doors: Vec<Door>,
    limits: &LaneLimits,
    sessions: &SessionConfiguration,
) -> Installation {
    let longest = NonZeroU64::new(sessions.max_duration_seconds.into());
    Installation {
        doors,
        menura_version: menura_version().unwrap_or_default(),
        limits: stated_limits(limits),
        client_time_zone_allowed: sessions.allow_client_time_zone,
        max_session_seconds: longest.unwrap_or(NonZeroU64::MIN),
    }
}

/// The limits a request or its user can reach, with the names of `[limits.defaults]` and sizes
/// in bytes (DIS-7.1a). The number and the resources of the worker processes are not limits of
/// an identity.
fn stated_limits(limits: &LaneLimits) -> Map<String, Value> {
    let stated = [
        ("timeout_seconds", limits.timeout.as_secs()),
        ("max_rows", limits.max_rows),
        ("max_result_bytes", limits.max_result_bytes.bytes()),
        ("requests_per_minute", limits.requests_per_minute.get()),
        ("concurrent_requests", limits.concurrent_requests.get()),
    ];
    let member = |(name, limit): (&str, u64)| (name.to_owned(), Value::from(limit));
    stated.into_iter().map(member).collect()
}

/// The compiler and the components of the discover functions, which read the same loaded models,
/// over the versions of `registry`.
pub fn compiling(
    inputs: &DataInputs<'_>,
    registry: &Arc<DurableModelRegistry<&'static Place>>,
) -> (Arc<SemanticCompiler>, DiscoverComponents) {
    let loaded = Arc::new(LoadedModels::new());
    let compiler = Arc::new(SemanticCompiler::sharing(Arc::clone(&loaded)));
    let versions = Arc::clone(registry) as Arc<dyn ModelVersions>;
    let describer = Arc::new(SemanticDescriber::new(versions, loaded));
    let doors = inputs.discover.doors.clone();
    let components = DiscoverComponents {
        describer: Arc::clone(&describer) as _,
        sources: describer,
        values: Arc::new(FieldQuestions),
        freshness: Arc::new(ManifestFreshness),
        explainer: Arc::clone(&compiler) as _,
        installation: installation(doors, &inputs.limits, &inputs.sessions.configuration),
        settings: inputs.discover.settings.clone(),
    };
    (compiler, components)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use accipiter_ports::ByteSize;
    use serde_json::json;

    use super::*;

    #[test]
    fn dis_7_1a_the_limits_are_those_in_force_with_the_names_of_the_configuration() {
        let limits = LaneLimits {
            timeout: Duration::from_secs(30),
            max_rows: 1_000_000,
            max_result_bytes: ByteSize::new(512 << 20),
            requests_per_minute: NonZeroU64::new(120).unwrap(),
            concurrent_requests: NonZeroU64::new(8).unwrap(),
            worker_memory: ByteSize::new(4 << 30),
            worker_temp: ByteSize::new(8 << 30),
        };
        let expected = json!({
            "timeout_seconds": 30,
            "max_rows": 1_000_000,
            "max_result_bytes": 536_870_912,
            "requests_per_minute": 120,
            "concurrent_requests": 8,
        });
        assert_eq!(Value::Object(stated_limits(&limits)), expected);
    }

    #[test]
    fn dis_7_1a_only_the_doors_turned_on_are_listed() {
        assert_eq!(doors_on(&DoorSwitch::Off), Vec::new());
    }
}
