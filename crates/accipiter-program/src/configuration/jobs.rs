//! `[jobs]`: the results of the jobs kept in the work place, with their key, their quotas and
//! their expiry, and the limits of the exports and of the sets of pages (JOB-1.4, JOB-1.6).
//! Without the section there are no jobs. The processes that run them are those of
//! `[limits.lanes.background]` (LIM-2.5a).

use std::ops::RangeInclusive;
use std::time::Duration;

use accipiter_core::{BatchSettings, ExportSettings, JobSettings, JobTimes, PageSettings};
use accipiter_limits::LimitsSettings;
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::cache::CacheConfiguration;
use super::form::{enumerated_list, table_at};
use super::limits::byte_size;
use super::merged::Found;
use super::problem::Problem;
use super::secret_files::secret_reference;

/// The keys the section requires (JOB-1.6).
const REQUIRED: [&str; 3] = [
    "encryption_key",
    "max_stored_bytes_per_user",
    "max_stored_bytes_total",
];

/// The lane whose worker processes run the jobs (LIM-2.1).
const LANE: &str = "background";

/// The formats an export may have (JOB-5.2).
const FORMATS: [&str; 2] = ["parquet", "arrow"];

/// Seven days, in seconds: the longest a result or a file is kept.
const LONGEST_TTL: u64 = 604_800;

/// `jobs.result_ttl_seconds` when it is absent.
const RESULT_TTL: u64 = 86_400;

/// `jobs.pages.max_ttl_seconds` when it is absent.
const PAGES_TTL: u64 = 14_400;

/// `jobs.pages.idle_ttl_seconds` when it is absent.
const IDLE_TTL: u64 = 1_800;

/// `jobs.exports.max_rows` when it is absent, if the lane admits them (JOB-5.5).
const EXPORT_ROWS: u64 = 100_000_000;

/// `jobs.exports.max_bytes` when it is absent, if the lane admits them (JOB-5.5).
const EXPORT_BYTES: u64 = 8 << 30;

/// What `[jobs]` configures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobsConfiguration {
    /// The limits and the durations of the jobs.
    pub settings: JobSettings,
    /// `jobs.encryption_key`, unlike every other key (JOB-1.4a, OPS-4.3a).
    pub key: SecretReference,
}

/// The required keys of `[jobs]` of `table` that are missing.
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    let Some(section) = table_at(table, "jobs") else {
        return;
    };
    for key in REQUIRED {
        if !section.contains_key(key) {
            found.push((format!("jobs.{key}"), Problem::Required));
        }
    }
}

/// The jobs of `table`, a configuration whose form is valid, which run in the lane `background`
/// of `limits`, with the `batches` of the API door; `None` without the section, or when a value of it was reported.
pub fn jobs(
    table: &Table,
    limits: Option<&LimitsSettings>,
    cache: &CacheConfiguration,
    batches: BatchSettings,
    found: &mut Vec<Found>,
) -> Option<JobsConfiguration> {
    let section = table_at(table, "jobs")?;
    let mut keys = Keys {
        path: "jobs",
        section,
        found,
    };
    let result_ttl = keys.integer("result_ttl_seconds", 60..=LONGEST_TTL, RESULT_TTL);
    let concurrent = keys.integer("max_concurrent_per_user", 1..=100, 4);
    let requeue = keys.integer("requeue_on_interruption", 0..=5, 1);
    let wait = keys.integer("status_wait_max_seconds", 1..=60, 30);
    let total = keys.bytes("max_stored_bytes_total", most_stored(table, cache));
    let per_user = keys.bytes("max_stored_bytes_per_user", total.unwrap_or(u64::MAX));
    let lane = limits?.lane(LANE)?;
    let exports = exports(
        section,
        lane.limits.max_rows,
        lane.limits.max_result_bytes.bytes(),
        found,
    );
    let pages = pages(section, result_ttl, found);
    Some(JobsConfiguration {
        settings: JobSettings {
            result_ttl: Duration::from_secs(result_ttl),
            max_concurrent_per_user: concurrent,
            max_stored_bytes_per_user: per_user?,
            max_stored_bytes_total: total?,
            requeue_on_interruption: u32::try_from(requeue).ok()?,
            status_wait_max: Duration::from_secs(wait),
            workers: lane.workers.get(),
            queue_length: lane.queue_length.get(),
            queue_wait: lane.queue_wait,
            exports,
            pages,
            batches,
            one_replica: false,
            times: JobTimes::default(),
        },
        key: secret_reference(section.get("encryption_key")?.as_str()?)?,
    })
}

/// The most that all the results may take: 80 % of the work place, less the shared tier of the
/// cache, so that the closed sessions keep their room (OPS-2.6, CCH-5.4b).
fn most_stored(table: &Table, cache: &CacheConfiguration) -> u64 {
    let work = table_at(table, "storage")
        .and_then(|storage| table_at(storage, "work"))
        .and_then(|work| work.get("max_bytes"))
        .and_then(Value::as_str)
        .and_then(byte_size);
    let shared = cache.shared.as_ref();
    let shared = shared.map_or(0, |shared| shared.settings.max_bytes.bytes());
    work.map_or(u64::MAX, |work| {
        (work / 5 * 4 + work % 5 * 4 / 5).saturating_sub(shared)
    })
}

/// `[jobs.exports]` of `section`, whose maximums are not above those of the lane: `max_rows` rows
/// and `max_bytes` bytes.
fn exports(
    section: &Table,
    max_rows: u64,
    max_bytes: u64,
    found: &mut Vec<Found>,
) -> ExportSettings {
    let absent = Table::new();
    let section = table_at(section, "exports").unwrap_or(&absent);
    let path = "jobs.exports";
    enumerated_list(section, "formats", path, &FORMATS, found);
    let formats = section.get("formats").and_then(Value::as_array);
    let offers = |format: &str| {
        formats.is_none_or(|formats| formats.iter().any(|it| it.as_str() == Some(format)))
    };
    let mut keys = Keys {
        path,
        section,
        found,
    };
    ExportSettings {
        parquet: offers("parquet"),
        arrow: offers("arrow"),
        max_rows: keys.integer("max_rows", 1..=max_rows, EXPORT_ROWS.min(max_rows)),
        max_bytes: keys
            .bytes("max_bytes", max_bytes)
            .unwrap_or(EXPORT_BYTES.min(max_bytes)),
        file_ttl: Duration::from_secs(keys.integer(
            "file_ttl_seconds",
            60..=LONGEST_TTL,
            RESULT_TTL,
        )),
    }
}

/// `[jobs.pages]` of `section`, whose sets live no longer than a result, `result_ttl` seconds.
fn pages(section: &Table, result_ttl: u64, found: &mut Vec<Found>) -> PageSettings {
    let absent = Table::new();
    let section = table_at(section, "pages").unwrap_or(&absent);
    let mut keys = Keys {
        path: "jobs.pages",
        section,
        found,
    };
    let max_page_rows = keys.integer("max_page_rows", 1..=100_000, 10_000);
    let longest = keys.integer("max_ttl_seconds", 1..=result_ttl, PAGES_TTL.min(result_ttl));
    let idle = keys.integer("idle_ttl_seconds", 60..=longest, IDLE_TTL.min(longest));
    PageSettings {
        max_page_rows,
        idle_ttl: Duration::from_secs(idle),
        max_ttl: Duration::from_secs(longest),
    }
}

/// The keys of one table, and what was found in them.
struct Keys<'a> {
    path: &'a str,
    section: &'a Table,
    found: &'a mut Vec<Found>,
}

impl Keys<'_> {
    /// The integer at `key` within `range`, or `default` when it is absent or reported.
    fn integer(&mut self, key: &str, range: RangeInclusive<u64>, default: u64) -> u64 {
        let Some(value) = self.section.get(key) else {
            return default;
        };
        let number = value.as_integer().and_then(|it| u64::try_from(it).ok());
        self.within(key, number.filter(|number| range.contains(number)))
            .unwrap_or(default)
    }

    /// The byte size at `key`, from 1 to `most`, or `None` when it is absent or reported.
    fn bytes(&mut self, key: &str, most: u64) -> Option<u64> {
        let size = self.section.get(key)?.as_str().and_then(byte_size);
        self.within(key, size.filter(|size| (1..=most).contains(size)))
    }

    /// `value`, reporting `key` when there is none.
    fn within(&mut self, key: &str, value: Option<u64>) -> Option<u64> {
        if value.is_none() {
            let key = format!("{}.{key}", self.path);
            self.found.push((key, Problem::ValueNotAllowed));
        }
        value
    }
}

#[cfg(test)]
mod tests;
