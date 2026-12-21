//! The general limits, `[limits.defaults]`: every key is required, and the settings of the one
//! lane of 0.3.0 are built from them (LIM-1.1, ADM-2.9, ADM-2.12).

use std::num::NonZeroU64;
use std::time::Duration;

use accipiter_limits::LaneLimits;
use accipiter_ports::ByteSize;
use toml::{Table, Value};

use super::form::table_at;
use super::merged::Found;
use super::problem::Problem;

/// The keys of `[limits.defaults]` that hold a byte size (ADM-2.9).
const BYTE_KEYS: [&str; 3] = ["max_result_bytes", "worker_memory", "worker_temp"];

/// The keys of `[limits.defaults]` that hold a count or a duration: an integer of at least 1
/// (ADM-2.9, decision 0077).
const COUNT_KEYS: [&str; 6] = [
    "timeout_seconds",
    "max_rows",
    "requests_per_minute",
    "concurrent_requests",
    "workers",
    "worker_threads",
];

/// The tables of `[limits]` whose function 0.3.0 does not offer: one lane serves every request
/// (ADM-2.9, ADM-2.12).
const LATER_TABLES: [&str; 2] = ["lanes", "circuit_breaker"];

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

/// `[limits.defaults]`, if present.
fn defaults(table: &Table) -> Option<&Table> {
    table_at(table, "limits").and_then(|limits| table_at(limits, "defaults"))
}

/// Every key of `[limits.defaults]` missing, and every value outside its form (LIM-1.1,
/// ADM-2.9).
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    let defaults = defaults(table);
    let key = |name: &str| format!("limits.defaults.{name}");
    for name in BYTE_KEYS {
        match defaults.and_then(|defaults| defaults.get(name)) {
            None => found.push((key(name), Problem::Required)),
            Some(value) if value.as_str().and_then(byte_size).is_none() => {
                found.push((key(name), Problem::ValueNotAllowed));
            }
            Some(_) => {}
        }
    }
    for name in COUNT_KEYS {
        match defaults.and_then(|defaults| defaults.get(name)) {
            None => found.push((key(name), Problem::Required)),
            Some(value) if count(value).is_none() => {
                found.push((key(name), Problem::ValueNotAllowed));
            }
            Some(_) => {}
        }
    }
}

/// The count at `value`, if it is an integer of at least 1 (ADM-2.9).
/// A count or a duration: an integer of at least 1 (ADM-2.9, decision 0077).
pub(super) fn count(value: &Value) -> Option<NonZeroU64> {
    value
        .as_integer()
        .and_then(|integer| u64::try_from(integer).ok())
        .and_then(NonZeroU64::new)
}

/// The limits of the one lane of 0.3.0, the general ones, from a configuration whose form is
/// valid (LIM-1.1). A table of `[limits]` that 0.3.0 does not offer is `not yet available`
/// (ADM-2.12).
pub fn lane_limits(table: &Table, found: &mut Vec<Found>) -> Option<LaneLimits> {
    if let Some(limits) = table_at(table, "limits") {
        for name in LATER_TABLES {
            if limits.contains_key(name) {
                found.push((format!("limits.{name}"), Problem::NotYetAvailable));
            }
        }
    }
    let defaults = defaults(table)?;
    let bytes = |name: &str| {
        let size = defaults
            .get(name)
            .and_then(Value::as_str)
            .and_then(byte_size);
        size.map(ByteSize::new)
    };
    let counted = |name: &str| defaults.get(name).and_then(count);
    let lane = LaneLimits {
        timeout: Duration::from_secs(counted("timeout_seconds")?.get()),
        max_rows: counted("max_rows")?.get(),
        max_result_bytes: bytes("max_result_bytes")?,
        requests_per_minute: counted("requests_per_minute")?,
        concurrent_requests: counted("concurrent_requests")?,
        worker_memory: bytes("worker_memory")?,
        worker_temp: bytes("worker_temp")?,
    };
    Some(lane)
}

/// The general limits of the reference (`spec/reference/configuration.md`), for the tests of
/// whole configurations.
#[cfg(test)]
pub const GENERAL_LIMITS: &str = "[limits.defaults]\ntimeout_seconds = 30\nmax_rows = 1000000\n\
                                  max_result_bytes = \"512MB\"\nrequests_per_minute = 120\n\
                                  concurrent_requests = 8\nworkers = 4\nworker_memory = \"4GB\"\n\
                                  worker_threads = 4\nworker_temp = \"8GB\"\n";

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULTS: &str = GENERAL_LIMITS;

    fn findings(text: &str) -> Vec<Found> {
        let mut found = Vec::new();
        form_findings(&text.parse().unwrap(), &mut found);
        found
    }

    #[test]
    fn adm_2_9b_byte_sizes_are_an_integer_and_one_unit_of_powers_of_1024() {
        assert_eq!(byte_size("512MB"), Some(536_870_912));
        assert_eq!(byte_size("0B"), Some(0));
        assert_eq!(byte_size("1KB"), Some(1024));
        assert_eq!(byte_size("2TB"), Some(2 << 40));
        for invalid in [
            "", "MB", "512", "512 MB", "1.5GB", "-1MB", "+1MB", "512mb", "512PB", "512MBB",
        ] {
            assert_eq!(byte_size(invalid), None, "{invalid}");
        }
        assert_eq!(byte_size("17179869184TB"), None);
    }

    #[test]
    fn lim_1_4_no_limit_is_declared_by_role_scope_or_attribute() {
        let reference = include_str!("../../../../spec/reference/configuration.md");
        let mut in_limits = false;
        let mut keys = 0;
        for line in reference.lines().map(str::trim) {
            if line.starts_with('[') {
                in_limits = line.trim_start_matches('[').starts_with("limits");
                continue;
            }
            let Some((key, _)) = line.split_once('=') else {
                continue;
            };
            if in_limits && !key.trim_start().starts_with('#') {
                keys += 1;
                for word in ["role", "scope", "attribute", "claim"] {
                    assert!(!key.contains(word), "{key}");
                }
            }
        }
        assert!(keys > 0);
    }

    #[test]
    fn lim_1_1_every_general_limit_is_required() {
        let all: Vec<&str> = BYTE_KEYS.into_iter().chain(COUNT_KEYS).collect();
        let missing = findings("[identity]\nresource = \"r\"\n");
        assert_eq!(missing.len(), all.len());
        for name in all {
            assert!(missing.contains(&(format!("limits.defaults.{name}"), Problem::Required)));
        }
        assert_eq!(findings(DEFAULTS), vec![]);
        let without_timeout = DEFAULTS.replace("timeout_seconds = 30\n", "");
        assert_eq!(
            findings(&without_timeout),
            vec![(
                "limits.defaults.timeout_seconds".to_owned(),
                Problem::Required
            )]
        );
    }

    #[test]
    fn lim_1_1_general_limits_outside_their_form_are_not_allowed() {
        let text = DEFAULTS
            .replace("\"512MB\"", "\"512 MB\"")
            .replace("max_rows = 1000000", "max_rows = -1")
            .replace("concurrent_requests = 8", "concurrent_requests = 0");
        assert_eq!(
            findings(&text),
            vec![
                (
                    "limits.defaults.max_result_bytes".to_owned(),
                    Problem::ValueNotAllowed
                ),
                (
                    "limits.defaults.max_rows".to_owned(),
                    Problem::ValueNotAllowed
                ),
                (
                    "limits.defaults.concurrent_requests".to_owned(),
                    Problem::ValueNotAllowed
                ),
            ]
        );
    }

    #[test]
    fn adm_2_9b_counts_and_durations_are_integers_of_at_least_1() {
        for name in COUNT_KEYS {
            let with_value = |value: &str| {
                let (before, rest) = DEFAULTS.split_once(&format!("{name} = ")).unwrap();
                let (_, after) = rest.split_once('\n').unwrap();
                format!("{before}{name} = {value}\n{after}")
            };
            for value in ["0", "-1"] {
                let text = with_value(value);
                assert_eq!(
                    findings(&text),
                    vec![(format!("limits.defaults.{name}"), Problem::ValueNotAllowed)],
                    "{name} = {value}"
                );
            }
            assert_eq!(findings(&with_value("1")), vec![], "{name} = 1");
        }
    }

    #[test]
    fn lim_1_1_the_one_lane_takes_the_general_limits() {
        let mut found = Vec::new();
        let lane = lane_limits(&DEFAULTS.parse().unwrap(), &mut found).unwrap();
        assert_eq!(found, vec![]);
        assert_eq!(lane.timeout, Duration::from_secs(30));
        assert_eq!(lane.max_rows, 1_000_000);
        assert_eq!(lane.max_result_bytes, ByteSize::new(512 << 20));
        assert_eq!(lane.requests_per_minute.get(), 120);
        assert_eq!(lane.concurrent_requests.get(), 8);
        assert_eq!(lane.worker_memory, ByteSize::new(4 << 30));
        assert_eq!(lane.worker_temp, ByteSize::new(8 << 30));
    }

    #[test]
    fn adm_2_12_lanes_and_the_circuit_breaker_are_not_yet_available() {
        let text = format!(
            "{DEFAULTS}[limits.lanes.screen]\nworkers = 6\n\
             [limits.circuit_breaker]\nfailures_to_open = 5\n"
        );
        let mut found = Vec::new();
        assert!(lane_limits(&text.parse().unwrap(), &mut found).is_some());
        assert_eq!(
            found,
            vec![
                ("limits.lanes".to_owned(), Problem::NotYetAvailable),
                (
                    "limits.circuit_breaker".to_owned(),
                    Problem::NotYetAvailable
                ),
            ]
        );
    }
}
