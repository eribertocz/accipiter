//! Results, keys and publications for the tests of the cache.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

pub mod events;
pub mod replicas;
pub mod shared;
pub mod steps;
pub mod store;

use std::sync::Arc;

use accipiter_cache::{CacheSizes, ReplicaCache};
use accipiter_contracts::Timestamp;
use accipiter_ports::{
    AdoptedPublication, ByteSize, CachePartition, CachedResult, CatalogDocuments, DataVersion,
    DataVersions, ManifestId, PinKind, PublicationManifest, PublishedTable, ResultCache,
    ResultFacts, ResultKey, TablePin, TableVersion, TestClock, UtcTimestamp,
};
use arrow::array::{Array, Int64Array, RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema};

/// The mebibyte.
pub const MIB: u64 = 1 << 20;

/// The instant `seconds` after the epoch.
pub const fn at(seconds: i128) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(seconds * 1_000_000_000)
}

/// A clock at the epoch.
pub fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(at(0)))
}

/// A cache of at most `max_memory` bytes, and `max_entry` per entry.
pub fn cache(max_entry: u64, max_memory: u64) -> ReplicaCache {
    cache_at(max_entry, max_memory, clock())
}

/// As [`cache`], by `clock`.
pub fn cache_at(max_entry: u64, max_memory: u64, clock: Arc<TestClock>) -> ReplicaCache {
    let sizes = CacheSizes {
        max_entry: ByteSize::new(max_entry),
        max_memory: ByteSize::new(max_memory),
    };
    ReplicaCache::new(sizes, clock)
}

/// The key `key` in the partition of the engine `test` of version `1.0.0`.
pub fn key(key: &str) -> ResultKey {
    key_of("1.0.0", key)
}

/// The key `key` in the partition of the engine `test` of version `engine_version`.
pub fn key_of(engine_version: &str, key: &str) -> ResultKey {
    ResultKey {
        partition: CachePartition {
            dialect: "test".to_owned(),
            engine_version: engine_version.to_owned(),
        },
        key: key.to_owned(),
    }
}

/// The version `token` of `table`.
pub fn versions(pairs: &[(&str, &str)]) -> DataVersions {
    pairs
        .iter()
        .map(|(table, token)| DataVersion {
            table: (*table).to_owned(),
            token: (*token).to_owned(),
        })
        .collect()
}

/// A batch of `rows` rows of a number, a nullable number and a text.
pub fn batch(first: i64, rows: i64) -> RecordBatch {
    let schema = Schema::new(vec![
        Field::new("n", DataType::Int64, false),
        Field::new("maybe", DataType::Int64, true),
        Field::new("text", DataType::Utf8, false),
    ]);
    let numbers = first..first + rows;
    let columns: Vec<Arc<dyn Array>> = vec![
        Arc::new(Int64Array::from_iter_values(numbers.clone())),
        Arc::new(
            numbers
                .clone()
                .map(|number| (number % 3 != 0).then_some(number))
                .collect::<Int64Array>(),
        ),
        Arc::new(StringArray::from_iter_values(
            numbers.map(|number| format!("row {number}")),
        )),
    ];
    RecordBatch::try_new(Arc::new(schema), columns).unwrap()
}

/// The facts of a result of `rows` rows.
pub fn facts(rows: u64) -> ResultFacts {
    ResultFacts {
        rows,
        bytes: rows * 8,
        fingerprint: format!("fp-{rows}"),
        computed_at: at(5),
        plan_hash: "a".repeat(64),
    }
}

/// Stores `batches` under `key` with `versions`; `None` when it was not gathered whole.
pub fn store(
    cache: &ReplicaCache,
    key: &ResultKey,
    versions: DataVersions,
    batches: &[RecordBatch],
) -> Option<Arc<CachedResult>> {
    let mut gathering = cache.gather(key, Some(versions));
    let mut rows = 0;
    for batch in batches {
        rows += u64::try_from(batch.num_rows()).unwrap();
        gathering.add(batch, 8)?;
    }
    gathering.finish(facts(rows))
}

/// The publication `digit`, adopted at `adopted` and readable until `until`, whose tables are
/// `tables`, each with its token.
pub fn publication(
    digit: char,
    adopted: i128,
    until: i128,
    tables: &[(&str, &str)],
) -> AdoptedPublication {
    let tables = tables.iter().map(|(name, token)| PublishedTable {
        name: (*name).to_owned(),
        pin: TablePin {
            kind: PinKind::ParquetFiles,
            snapshot_id: None,
            version: TableVersion::DataToken((*token).to_owned()),
        },
        ..PublishedTable::live((*name).to_owned(), "test".to_owned(), String::new())
    });
    let manifest = PublicationManifest {
        published_at: Timestamp::try_from("2026-11-28T06:00:00Z".to_owned()).unwrap(),
        readable_until: at(until),
        tables: tables.collect(),
    };
    AdoptedPublication::new(
        ManifestId::new(&digit.to_string().repeat(32)).unwrap(),
        at(adopted),
        CatalogDocuments::new(Vec::new(), Vec::new()),
    )
    .with_manifest(manifest)
}
