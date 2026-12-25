//! What the discover functions take from the configuration in force: `[discover]` and what the
//! capabilities state of the installation (DIS-1.9, DIS-7.1).

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

use accipiter_catalog::UsageTables;
use accipiter_contracts::common::Door;
use accipiter_core::DiscoverComponents;
use accipiter_door_api::DoorSwitch;
use accipiter_limits::{LaneLimits, LimitsSettings};
use accipiter_ports::{AuditTrail, DiscoverSettings, Installation};
use accipiter_semantic::{DurableModelRegistry, SemanticCompiler, menura_version};
use accipiter_storage::places::Place;
use serde_json::{Map, Value};

use super::data::DataInputs;
use super::discover::{DiscoverSources, model_readers};
use crate::configuration::SessionConfiguration;

/// How often the background task checks the fields searched by value again. What changed is
/// decided by the active model and the publication offered.
const WAKE_INTERVAL: Duration = Duration::from_secs(10);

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
    limits: &LimitsSettings,
    sessions: &SessionConfiguration,
) -> Installation {
    let longest = NonZeroU64::new(sessions.max_duration_seconds.into());
    Installation {
        doors,
        menura_version: menura_version().unwrap_or_default(),
        limits: limits_by_lane(limits),
        client_time_zone_allowed: sessions.allow_client_time_zone,
        max_session_seconds: longest.unwrap_or(NonZeroU64::MIN),
    }
}

/// The limits of each lane with worker processes, by its name (DIS-7.1a).
fn limits_by_lane(limits: &LimitsSettings) -> Map<String, Value> {
    let lanes = limits.lanes.iter();
    lanes
        .map(|(lane, settings)| {
            let stated = Value::Object(stated_limits(&settings.limits));
            (lane.as_str().to_owned(), stated)
        })
        .collect()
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

impl DiscoverSources {
    /// The sources of the replica of `inputs`, whose alarms are recorded in `audit`.
    pub fn of(
        inputs: &DataInputs<'_>,
        registry: &Arc<DurableModelRegistry<&'static Place>>,
        audit: &Arc<impl AuditTrail + 'static>,
        usage: Arc<dyn UsageTables>,
    ) -> Self {
        Self {
            versions: Arc::clone(registry) as _,
            models: Arc::clone(registry) as _,
            publication: Arc::clone(&inputs.publications) as _,
            audit: Arc::clone(audit) as _,
            usage,
        }
    }
}

/// The compiler and the components of the discover functions over `sources`, with what `inputs`
/// holds of the configuration. The fields searched by value are checked from now on in the
/// background, until the runtime stops (DIS-9.2a).
pub fn discovered(
    inputs: &DataInputs<'_>,
    sources: DiscoverSources,
) -> (Arc<SemanticCompiler>, DiscoverComponents) {
    let doors = inputs.discover.doors.clone();
    let installation = installation(doors, &inputs.limits, &inputs.sessions.configuration);
    let settings = inputs.discover.settings.clone();
    let (compiler, discover, fields) = model_readers(sources, installation, settings);
    drop(tokio::spawn(async move {
        loop {
            fields.advance().await;
            tokio::time::sleep(WAKE_INTERVAL).await;
        }
    }));
    (compiler, discover)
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
