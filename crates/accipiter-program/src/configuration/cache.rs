//! `[cache]`: the memory of the result cache of a replica, and the shared tier between replicas
//! (CCH-1.7, CCH-11.1). Without the section, or with `enabled = false`, there is no cache.
//!
//! A value out of its range is `value not allowed` whether or not the cache is on, so that
//! turning it on finds nothing new.

use std::ops::RangeInclusive;
use std::time::Duration;

use accipiter_cache::{CacheSizes, DEFAULT_MAX_ENTRY, SharedSettings};
use accipiter_ports::ByteSize;
use accipiter_storage::secrets::SecretReference;
use toml::{Table, Value};

use super::form::table_at;
use super::limits::byte_size;
use super::merged::Found;
use super::problem::Problem;
use super::secret_files::secret_reference;

/// One mebibyte.
const MIB: u64 = 1 << 20;
/// The range of `cache.max_entry_bytes`.
const MAX_ENTRY: RangeInclusive<u64> = MIB..=1024 * MIB;
/// The least of `cache.memory.max_bytes` and of `cache.shared.max_bytes`.
const LEAST_TIER: u64 = 64 * MIB;
/// The keys of `[cache.shared]` that are counts or milliseconds, each with its range and the
/// value it has when it is absent.
const MAX_ENTRIES: Count = ("max_entries", 1_000..=1_000_000, 100_000);
const LOOKUP_TIMEOUT: Count = ("lookup_timeout_ms", 1..=1_000, 50);
const READ_TIMEOUT: Count = ("read_timeout_ms", 100..=30_000, 2_000);

/// A key, its range and its default.
type Count = (&'static str, RangeInclusive<u64>, u64);

/// What `[cache]` configures.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CacheConfiguration {
    /// The sizes of the memory tier; `None` without a cache.
    pub memory: Option<CacheSizes>,
    /// The tier the replicas share; `None` without it.
    pub shared: Option<SharedConfiguration>,
}

impl CacheConfiguration {
    /// The bytes that the memory tier takes at most; none without a cache.
    pub fn in_memory(&self) -> u64 {
        let memory = self.memory.as_ref();
        memory.map_or(0, |memory| memory.max_memory.bytes())
    }
}

/// What `[cache.shared]` configures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedConfiguration {
    /// Its size and its limits of time.
    pub settings: SharedSettings,
    /// `cache.shared.encryption_key`, unlike every other key (OPS-4.3a).
    pub key: SecretReference,
}

/// The keys of `[cache]` of `table` that are missing: the memory of a cache that is on, and the
/// size and the key of a shared tier.
pub fn form_findings(table: &Table, found: &mut Vec<Found>) {
    let Some(section) = table_at(table, "cache") else {
        return;
    };
    let mut required = |tier: &str, key: &str| {
        if table_at(section, tier).is_none_or(|tier| !tier.contains_key(key)) {
            found.push((format!("cache.{tier}.{key}"), Problem::Required));
        }
    };
    if is_on(section) {
        required("memory", "max_bytes");
    }
    if section.contains_key("shared") {
        required("shared", "max_bytes");
        required("shared", "encryption_key");
    }
}

/// The settings of `[cache]` of `table`, a configuration whose form is valid. A value out of its
/// range is reported on its key.
pub fn cache(table: &Table, found: &mut Vec<Found>) -> CacheConfiguration {
    let Some(section) = table_at(table, "cache") else {
        return CacheConfiguration::default();
    };
    let mut checked = Checked { found };
    let memory = checked.at(section, "memory", "max_bytes", &(LEAST_TIER..=u64::MAX));
    let largest_entry = memory.map_or(*MAX_ENTRY.end(), |memory| memory.min(*MAX_ENTRY.end()));
    let max_entry = checked.value(
        section.get("max_entry_bytes"),
        "cache.max_entry_bytes",
        &(*MAX_ENTRY.start()..=largest_entry),
    );
    let shared = checked.shared(section, table);
    if !is_on(section) {
        return CacheConfiguration::default();
    }
    CacheConfiguration {
        memory: memory.map(|memory| CacheSizes {
            max_entry: max_entry.map_or(DEFAULT_MAX_ENTRY, ByteSize::new),
            max_memory: ByteSize::new(memory),
        }),
        shared,
    }
}

/// Whether `section`, which is present, turns the cache on: only `enabled = false` turns it off
/// (CCH-1.7).
fn is_on(section: &Table) -> bool {
    section
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// The values read so far, and what was found in them.
struct Checked<'a> {
    found: &'a mut Vec<Found>,
}

impl Checked<'_> {
    /// `cache.<tier>.<key>` within `range`, or `None` when it is absent or reported.
    fn at(
        &mut self,
        section: &Table,
        tier: &str,
        key: &str,
        range: &RangeInclusive<u64>,
    ) -> Option<u64> {
        let value = table_at(section, tier).and_then(|tier| tier.get(key));
        self.value(value, &format!("cache.{tier}.{key}"), range)
    }

    fn value(
        &mut self,
        value: Option<&Value>,
        path: &str,
        range: &RangeInclusive<u64>,
    ) -> Option<u64> {
        let given = value?;
        let number = given
            .as_integer()
            .and_then(|number| u64::try_from(number).ok())
            .filter(|number| range.contains(number));
        if number.is_none() {
            self.found.push((path.to_owned(), Problem::ValueNotAllowed));
        }
        number
    }

    /// `[cache.shared]`, whose size is at most 80 % of `storage.work.max_bytes` of `table`;
    /// `None` when it is absent or a value of it was reported.
    fn shared(&mut self, section: &Table, table: &Table) -> Option<SharedConfiguration> {
        let work = table_at(table, "storage")
            .and_then(|storage| table_at(storage, "work"))
            .and_then(|work| work.get("max_bytes"))
            .and_then(Value::as_str)
            .and_then(byte_size);
        let most = work.map_or(u64::MAX, |work| work / 5 * 4 + work % 5 * 4 / 5);
        let max_bytes = self.at(section, "shared", "max_bytes", &(LEAST_TIER..=most));
        let mut count = |(key, range, default): Count| {
            let given = self.at(section, "shared", key, &range);
            given.unwrap_or(default)
        };
        let max_entries = count(MAX_ENTRIES);
        let lookup_timeout = Duration::from_millis(count(LOOKUP_TIMEOUT));
        let read_timeout = Duration::from_millis(count(READ_TIMEOUT));
        let key = table_at(section, "shared")?.get("encryption_key")?;
        Some(SharedConfiguration {
            settings: SharedSettings {
                max_bytes: ByteSize::new(max_bytes?),
                max_entries,
                lookup_timeout,
                read_timeout,
            },
            key: secret_reference(key.as_str()?)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &str = "[cache]\nenabled = true\n[cache.memory]\nmax_bytes = 67108864\n";
    const SHARED: &str = "[storage.work]\nmax_bytes = \"100MB\"\n[cache.shared]\n\
                          max_bytes = 67108864\nencryption_key = \"secret:cache\"\n";

    /// What is read of `text`, and every problem found, the missing keys first.
    fn read(text: &str) -> (CacheConfiguration, Vec<Found>) {
        let table = text.parse().unwrap();
        let mut found = Vec::new();
        form_findings(&table, &mut found);
        let configuration = cache(&table, &mut found);
        (configuration, found)
    }

    fn found(text: &str) -> Vec<Found> {
        read(text).1
    }

    fn not_allowed(key: &str) -> Vec<Found> {
        vec![(key.to_owned(), Problem::ValueNotAllowed)]
    }

    // Covers: behavior/cache.md#25
    #[test]
    fn cch_1_7_without_the_section_or_with_enabled_false_there_is_no_cache() {
        let off = ON.replace("true", "false");
        for text in ["", "[cache]\nenabled = false\n", &off] {
            assert_eq!(read(text), (CacheConfiguration::default(), Vec::new()));
        }
    }

    #[test]
    fn cch_11_1_the_memory_of_a_cache_that_is_on_is_mandatory() {
        let required = |key: &str| vec![(key.to_owned(), Problem::Required)];
        for text in ["[cache]\nenabled = true\n", "[cache]\n", "[cache.memory]\n"] {
            assert_eq!(found(text), required("cache.memory.max_bytes"), "{text}");
        }
        let (configuration, problems) = read(ON);
        assert_eq!(problems, Vec::new());
        let sizes = CacheSizes {
            max_entry: DEFAULT_MAX_ENTRY,
            max_memory: ByteSize::new(64 * MIB),
        };
        assert_eq!(configuration.memory, Some(sizes));
        assert_eq!(configuration.shared, None);
    }

    // Covers: behavior/cache.md#39
    #[test]
    fn cch_11_1_the_size_of_an_entry_is_in_its_range_and_not_above_the_memory() {
        let with = |memory: u64, entry: i64| {
            format!("[cache]\nmax_entry_bytes = {entry}\n[cache.memory]\nmax_bytes = {memory}\n")
        };
        let key = "cache.max_entry_bytes";
        let gibibyte = 1024 * MIB;
        assert_eq!(found(&with(2 * gibibyte, 1 << 20)), Vec::new());
        assert_eq!(found(&with(2 * gibibyte, 1 << 30)), Vec::new());
        for entry in [-1, 0, (1 << 20) - 1, (1 << 30) + 1] {
            assert_eq!(found(&with(2 * gibibyte, entry)), not_allowed(key));
        }
        assert_eq!(found(&with(64 * MIB, 64 << 20)), Vec::new());
        assert_eq!(found(&with(64 * MIB, (64 << 20) + 1)), not_allowed(key));
        let text = "[cache.memory]\nmax_bytes = 67108863\n";
        assert_eq!(found(text), not_allowed("cache.memory.max_bytes"));
    }

    #[test]
    fn cch_11_1_the_shared_tier_has_its_size_and_its_key() {
        let (configuration, problems) = read(&format!("{ON}{SHARED}"));
        assert_eq!(problems, Vec::new());
        let mut expected = SharedConfiguration {
            settings: SharedSettings {
                max_bytes: ByteSize::new(64 * MIB),
                max_entries: 100_000,
                lookup_timeout: Duration::from_millis(50),
                read_timeout: Duration::from_secs(2),
            },
            key: secret_reference("secret:cache").unwrap(),
        };
        assert_eq!(configuration.shared.as_ref(), Some(&expected));
        let given = "max_entries = 5000\nlookup_timeout_ms = 7\nread_timeout_ms = 900\n";
        let (configuration, problems) = read(&format!("{ON}{SHARED}{given}"));
        assert_eq!(problems, Vec::new());
        expected.settings.max_entries = 5_000;
        expected.settings.lookup_timeout = Duration::from_millis(7);
        expected.settings.read_timeout = Duration::from_millis(900);
        assert_eq!(configuration.shared, Some(expected));
        let missing: Vec<Found> = ["cache.shared.max_bytes", "cache.shared.encryption_key"]
            .map(|key| (key.to_owned(), Problem::Required))
            .into();
        assert_eq!(found(&format!("{ON}[cache.shared]\n")), missing);
        // 80 % of the work place is 83 886 080.
        for (size, expected) in [
            (83_886_080, Vec::new()),
            (83_886_081, not_allowed("cache.shared.max_bytes")),
            (67_108_863, not_allowed("cache.shared.max_bytes")),
        ] {
            let shared = SHARED.replace("67108864", &size.to_string());
            assert_eq!(found(&format!("{ON}{shared}")), expected, "{size}");
        }
    }

    #[test]
    fn cch_11_1_the_counts_of_the_shared_tier_are_in_their_ranges() {
        for (key, range, _) in [MAX_ENTRIES, LOOKUP_TIMEOUT, READ_TIMEOUT] {
            let with = |value: u64| found(&format!("{ON}{SHARED}{key} = {value}\n"));
            for value in [*range.start(), *range.end()] {
                assert_eq!(with(value), Vec::new(), "{key} = {value}");
            }
            for value in [range.start() - 1, range.end() + 1] {
                let path = format!("cache.shared.{key}");
                assert_eq!(with(value), not_allowed(&path), "{key} = {value}");
            }
        }
    }
}
