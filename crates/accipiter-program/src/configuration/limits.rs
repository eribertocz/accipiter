//! `[limits]`: the general limits, the lanes, the limits of some users and issuers, the circuit
//! breakers and the memory of the replica (LIM-1.1, LIM-2, LIM-4.6, LIM-9, ADM-2.9e).
//!
//! Every key is optional. An absent key of `[limits.defaults]` took its default before
//! (ADM-10.12); an absent key of a lane takes the general one (LIM-2.4a). A lane that no issuer
//! can use has no settings: it starts no process (LIM-2.5a).

mod overrides;

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::ops::RangeInclusive;
use std::time::Duration;

use accipiter_identity::{IdentitySettings, IssuerSettings};
use accipiter_limits::{
    CircuitSettings, LaneLimits, LaneSettings, LimitsSettings, declared_memory,
};
use accipiter_ports::{ByteSize, Lane};
use toml::{Table, Value};

use super::form::table_at;
use super::key_path::KeyPath;
use super::merged::Found;
use super::problem::Problem;

/// The lanes an issuer may have, in the order of LIM-2.1.
pub(super) const LANES: [&str; 3] = [SCREEN, "external", "agents"];

/// The lane that always has worker processes (LIM-2.5a).
const SCREEN: &str = "screen";

/// The lane of the jobs, and the one that computes questions before anyone asks them.
const BACKGROUND: &str = "background";
const WARM: &str = "warm";

/// The lanes of a kind of work, after the others in the order of LIM-2.1 (LIM-2.4b).
pub(super) const WORK_LANES: [&str; 2] = [BACKGROUND, WARM];

/// The keys that a lane of a kind of work does not take: a job counts in the lane of its caller,
/// and nobody asks what is warmed (LIM-2.4b).
const USER_KEYS: [&str; 2] = ["requests_per_minute", "concurrent_requests"];

/// The keys of `[limits]` that hold a byte size.
const MEMORY_KEYS: [&str; 2] = ["total_memory_budget", "main_process_reserve"];

/// The keys of `[limits.defaults]` and of a lane that hold a byte size (ADM-2.9).
const BYTE_KEYS: [&str; 3] = ["max_result_bytes", "worker_memory", "worker_temp"];

/// The keys of `[limits.defaults]` and of a lane that hold a count or a duration: an integer of at
/// least 1 (ADM-2.9, decision 0077).
const COUNT_KEYS: [&str; 6] = [
    "timeout_seconds",
    "max_rows",
    "requests_per_minute",
    "concurrent_requests",
    "workers",
    "worker_threads",
];

/// The range of `daily_quota_seconds`, of a lane and of an override (ADM-2.9e).
const DAILY_QUOTA: (&str, RangeInclusive<u64>) = ("daily_quota_seconds", 1..=86_400_000);

/// The keys only a lane has, with their ranges (ADM-2.9e).
const LANE_KEYS: [(&str, RangeInclusive<u64>); 3] = [
    ("queue_length", 1..=100_000),
    ("queue_wait_seconds", 1..=86_400),
    DAILY_QUOTA,
];

/// The keys of `[limits]` that hold a count or a duration, with their ranges (LIM-7.3, LIM-10.2).
const REPLICA_KEYS: [(&str, RangeInclusive<u64>); 2] = [
    ("max_in_flight_requests", 16..=100_000),
    ("slow_client_idle_seconds", 5..=600),
];

/// The keys of `[limits.circuit_breaker]`, with their ranges (ADM-2.9e).
const CIRCUIT_KEYS: [(&str, RangeInclusive<u64>); 2] = [
    ("failures_to_open", 1..=1_000),
    ("probe_interval_seconds", 1..=3_600),
];

/// The consecutive failures that open a circuit breaker, by default (LIM-9.2).
const FAILURES_TO_OPEN: u64 = 5;

/// The seconds between two probes, by default (LIM-9.3).
const PROBE_INTERVAL_SECONDS: u64 = 10;

/// What the main process takes besides the cache when `main_process_reserve` is absent: 1 GB
/// (LIM-2.6).
const DEFAULT_RESERVE: u64 = 1 << 30;

/// The units of a byte size and their powers of 1024 (ADM-2.9).
const UNITS: [(&str, u32); 5] = [("KB", 1), ("MB", 2), ("GB", 3), ("TB", 4), ("B", 0)];

/// The number of bytes of a byte size such as `"512MB"`: an integer followed by one unit, with
/// no space and no fraction (ADM-2.9).
pub fn byte_size(text: &str) -> Option<u64> {
    let (digits, power) = UNITS
        .iter()
        .find_map(|(unit, power)| Some((text.strip_suffix(unit)?, *power)))?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits
        .parse::<u64>()
        .ok()?
        .checked_mul(1024_u64.checked_pow(power)?)
}

/// A count or a duration: an integer of at least 1 (ADM-2.9, decision 0077).
pub(super) fn count(value: &Value) -> Option<NonZeroU64> {
    value
        .as_integer()
        .and_then(|integer| u64::try_from(integer).ok())
        .and_then(NonZeroU64::new)
}

/// Every value of `[limits]` and `[deployment]` outside its form (LIM-1.1, ADM-2.9, ADM-2.9e).
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    let limits = table_at(table, "limits");
    if let Some(limits) = limits {
        byte_findings(limits, "limits", &MEMORY_KEYS, found);
        range_findings(limits, "limits", &REPLICA_KEYS, found);
        if let Some(defaults) = table_at(limits, "defaults") {
            lane_findings(defaults, "limits.defaults", found);
        }
        let lanes = table_at(limits, "lanes");
        for name in LANES.into_iter().chain(WORK_LANES) {
            if let Some(lane) = lanes.and_then(|lanes| table_at(lanes, name)) {
                lane_findings(lane, &format!("limits.lanes.{name}"), found);
            }
        }
        for name in WORK_LANES {
            let lane = lanes.and_then(|lanes| table_at(lanes, name));
            for key in USER_KEYS {
                if lane.is_some_and(|lane| lane.get(key).and_then(count).is_some()) {
                    let key = format!("limits.lanes.{name}.{key}");
                    found.push((key, Problem::ValueNotAllowed));
                }
            }
        }
        overrides::form_findings(limits, found);
        if let Some(circuit) = table_at(limits, "circuit_breaker") {
            range_findings(circuit, "limits.circuit_breaker", &CIRCUIT_KEYS, found);
        }
    }
    let one = [("expected_replicas", 1..=u64::MAX)];
    if let Some(deployment) = table_at(table, "deployment") {
        range_findings(deployment, "deployment", &one, found);
    }
    let engine = KeyPath::default().key("executors").key("duckdb");
    let sources_path = engine.key("sources");
    for (name, source) in sources(table) {
        let path = sources_path.key(name).text();
        let most = [("max_concurrent_queries", 1..=u64::MAX)];
        range_findings(source, &path, &most, found);
    }
}

/// The values of `section`, at `path`, that are the general limits or those of a lane.
fn lane_findings(section: &Table, path: &str, found: &mut Vec<Found>) {
    byte_findings(section, path, &BYTE_KEYS, found);
    let counts = COUNT_KEYS.map(|key| (key, 1..=u64::MAX));
    range_findings(section, path, &counts, found);
    range_findings(section, path, &LANE_KEYS, found);
}

/// Every byte size of `keys` in `section`, at `path`, that is not one.
fn byte_findings(section: &Table, path: &str, keys: &[&str], found: &mut Vec<Found>) {
    for key in keys {
        if let Some(value) = section.get(*key)
            && value.as_str().and_then(byte_size).is_none()
        {
            found.push((format!("{path}.{key}"), Problem::ValueNotAllowed));
        }
    }
}

/// Every integer of `keys` in `section`, at `path`, outside its range.
fn range_findings(
    section: &Table,
    path: &str,
    keys: &[(&str, RangeInclusive<u64>)],
    found: &mut Vec<Found>,
) {
    for (key, range) in keys {
        let within = |value: &Value| count(value).is_some_and(|count| range.contains(&count.get()));
        if section.get(*key).is_some_and(|value| !within(value)) {
            found.push((format!("{path}.{key}"), Problem::ValueNotAllowed));
        }
    }
}

/// The tables of `[executors.duckdb.sources]`, by name (EXD-4.1).
fn sources(table: &Table) -> impl Iterator<Item = (&String, &Table)> {
    let sources = table_at(table, "executors")
        .and_then(|executors| table_at(executors, "duckdb"))
        .and_then(|engine| table_at(engine, "sources"));
    let sources = sources.into_iter().flatten();
    sources.filter_map(|(name, source)| Some((name, source.as_table()?)))
}

/// The settings of the limits of a configuration whose form is valid, with the issuers `identity`
/// and a cache of `cache_bytes` in memory. An override that contradicts the rest is `value not
/// allowed` (LIM-4.6).
pub fn limits(
    table: &Table,
    identity: Option<&IdentitySettings>,
    cache_bytes: u64,
    found: &mut Vec<Found>,
) -> Option<LimitsSettings> {
    let section = table_at(table, "limits")?;
    let declared = table_at(section, "lanes");
    let issuers = identity.map_or(&[][..], IdentitySettings::issuers);
    let overrides = overrides::overrides(section, identity, found);
    let general = Section {
        own: table_at(section, "defaults")?,
        general: None,
    };
    let mut lanes = Vec::new();
    for name in LANES.into_iter().chain(WORK_LANES) {
        let lane = Lane::new(name.to_owned());
        let used = match name {
            BACKGROUND => table.contains_key("jobs"),
            WARM => cache_bytes > 0 && declared.is_some_and(|lanes| lanes.contains_key(WARM)),
            _ => is_used(&lane, issuers),
        };
        if used {
            let own = declared.and_then(|lanes| table_at(lanes, name));
            lanes.push((lane, lane_settings(name, own, general.own)?));
        }
    }
    let bytes = |key| section.get(key).and_then(Value::as_str).and_then(byte_size);
    let reserve = bytes("main_process_reserve").unwrap_or(DEFAULT_RESERVE);
    Some(LimitsSettings {
        defaults: general.limits()?,
        memory: declared_memory(&lanes, reserve, cache_bytes, bytes("total_memory_budget")),
        lanes,
        overrides,
        sources: source_maximums(table),
        circuit: circuit(table_at(section, "circuit_breaker")),
    })
}

/// Whether `lane` starts its processes: `screen` always, another when some request of `issuers`
/// goes to it (LIM-2.5a), at a door that is turned on: those of the MCP door go to `agents`
/// (MCP-1.4). Those of a kind of work do not depend on the issuers.
fn is_used(lane: &Lane, issuers: &[IssuerSettings]) -> bool {
    lane.as_str() == SCREEN || issuers.iter().any(|issuer| issuer.uses_lane(lane))
}

/// The maximum each declared source has, if it declares one (LIM-9.1).
fn source_maximums(table: &Table) -> BTreeMap<String, Option<NonZeroU64>> {
    let maximum = |source: &Table| source.get("max_concurrent_queries").and_then(count);
    sources(table)
        .map(|(name, source)| (name.clone(), maximum(source)))
        .collect()
}

/// The circuit breakers of `[limits.circuit_breaker]`, each key with its default when absent.
fn circuit(section: Option<&Table>) -> CircuitSettings {
    let value = |key: &str, default: u64| {
        let given = section.and_then(|section| section.get(key));
        let default = NonZeroU64::MIN.saturating_add(default - 1);
        given.and_then(count).unwrap_or(default)
    };
    CircuitSettings {
        failures_to_open: value("failures_to_open", FAILURES_TO_OPEN),
        probe_interval: Duration::from_secs(
            value("probe_interval_seconds", PROBE_INTERVAL_SECONDS).get(),
        ),
    }
}

/// The keys of a lane, those it declares before the general ones (LIM-1.1, LIM-2.4a).
struct Section<'a> {
    own: &'a Table,
    general: Option<&'a Table>,
}

impl Section<'_> {
    fn value(&self, key: &str) -> Option<&Value> {
        let general = || self.general.and_then(|general| general.get(key));
        self.own.get(key).or_else(general)
    }

    fn count(&self, key: &str) -> Option<NonZeroU64> {
        self.value(key).and_then(count)
    }

    fn bytes(&self, key: &str) -> Option<ByteSize> {
        let size = self
            .value(key)
            .and_then(Value::as_str)
            .and_then(byte_size)?;
        Some(ByteSize::new(size))
    }

    fn limits(&self) -> Option<LaneLimits> {
        Some(LaneLimits {
            timeout: Duration::from_secs(self.count("timeout_seconds")?.get()),
            max_rows: self.count("max_rows")?.get(),
            max_result_bytes: self.bytes("max_result_bytes")?,
            requests_per_minute: self.count("requests_per_minute")?,
            concurrent_requests: self.count("concurrent_requests")?,
            worker_memory: self.bytes("worker_memory")?,
            worker_temp: self.bytes("worker_temp")?,
        })
    }
}

/// The defaults of the queue of `lane`: its length and its longest wait in seconds (LIM-5).
const fn queue_defaults(lane: &str) -> (u64, u64) {
    match lane.as_bytes() {
        b"external" => (20, 5),
        b"agents" => (40, 10),
        b"background" => (200, 3_600),
        b"warm" => (1_000, 7_200),
        _ => (60, 10),
    }
}

/// The settings of the lane `name`, whose table is `own`, over the `general` limits (LIM-2.4a).
fn lane_settings(name: &str, own: Option<&Table>, general: &Table) -> Option<LaneSettings> {
    let empty = Table::new();
    let lane = Section {
        own: own.unwrap_or(&empty),
        general: Some(general),
    };
    // Only `screen` takes the general number of processes; any other lane has one by default.
    let own_workers = lane.own.get("workers").and_then(count);
    let workers = match own_workers {
        None if name == SCREEN => lane.count("workers")?,
        own => own.unwrap_or(NonZeroU64::MIN),
    };
    let (length, wait) = queue_defaults(name);
    let queue = |key: &str, default: u64| {
        let default = NonZeroU64::MIN.saturating_add(default - 1);
        lane.own.get(key).and_then(count).unwrap_or(default)
    };
    let threads = u32::try_from(lane.count("worker_threads")?.get()).unwrap_or(u32::MAX);
    Some(LaneSettings {
        limits: lane.limits()?,
        workers,
        worker_threads: NonZeroU32::new(threads)?,
        queue_length: queue("queue_length", length),
        queue_wait: Duration::from_secs(queue("queue_wait_seconds", wait).get()),
        daily_quota_seconds: lane.own.get(DAILY_QUOTA.0).and_then(count),
    })
}

/// The general limits of the reference (`spec/reference/configuration.md`), for the tests of
/// whole configurations.
#[cfg(test)]
pub const GENERAL_LIMITS: &str = "[limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
                                  max_result_bytes = \"512MB\"\nrequests_per_minute = 120\n\
                                  concurrent_requests = 8\nworkers = 4\nworker_memory = \"4GB\"\n\
                                  worker_threads = 4\nworker_temp = \"8GB\"\n";

#[cfg(test)]
mod tests;
