//! What is stored, under which key, and what is not (CCH-1, CCH-2).

#![cfg(test)]

mod cache_support;

use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use accipiter_cache::{DEFAULT_MAX_ENTRY, ReplicaCache};
use accipiter_ports::ResultCache;
use arrow::array::{ArrayRef, RecordBatch, StringArray};
use cache_support::{MIB, at, batch, cache, clock, facts, key, key_of, store, versions};

/// The batches of `found`.
fn batches(found: &accipiter_ports::CachedResult) -> Vec<RecordBatch> {
    found
        .batches
        .iter()
        .map(|kept| kept.batch.clone())
        .collect()
}

#[test]
fn cch_1_3_a_result_is_found_under_its_whole_key_and_no_other() {
    let cache = cache(MIB, 64 * MIB);
    let stored = [batch(0, 100), batch(100, 7)];
    store(&cache, &key("abcdef"), versions(&[("sales", "1")]), &stored).unwrap();
    let found = cache.held(&key("abcdef")).unwrap();
    assert_eq!(batches(&found), stored);
    assert_eq!(found.facts, facts(107));
    for other in ["abcde", "abcdefg", "ABCDEF", ""] {
        assert!(cache.held(&key(other)).is_none(), "{other}");
    }
}

#[test]
fn cch_1_3a_an_entry_is_found_only_in_the_partition_of_its_engine() {
    let cache = cache(MIB, 64 * MIB);
    store(&cache, &key_of("1.0.0", "k"), versions(&[]), &[batch(0, 3)]).unwrap();
    assert!(cache.held(&key_of("1.0.1", "k")).is_none());
    let mut other = key_of("1.0.0", "k");
    other.partition.dialect = "another".to_owned();
    assert!(cache.held(&other).is_none());
    assert!(cache.held(&key_of("1.0.0", "k")).is_some());
}

#[test]
fn cch_1_1_an_emptied_cache_only_misses_and_a_delivery_goes_on() {
    let cache = cache(MIB, 64 * MIB);
    store(&cache, &key("k"), versions(&[]), &[batch(0, 50)]).unwrap();
    let delivered = cache.held(&key("k")).unwrap();
    cache.clear();
    assert!(cache.held(&key("k")).is_none());
    assert_eq!(batches(&delivered), [batch(0, 50)]);
    assert!(cache.bytes() > 0, "the delivery still takes its memory");
    drop(delivered);
    assert_eq!((cache.entries(), cache.bytes()), (0, 0));
}

#[test]
fn cch_1_7_without_the_section_nothing_is_stored_and_no_memory_is_kept() {
    let cache = ReplicaCache::off(clock());
    assert!(!cache.is_on());
    let shared = store(
        &cache,
        &key("k"),
        versions(&[("sales", "1")]),
        &[batch(0, 10)],
    );
    assert_eq!(batches(&shared.unwrap()), [batch(0, 10)]);
    assert!(cache.held(&key("k")).is_none());
    assert_eq!((cache.entries(), cache.bytes()), (0, 0));
}

#[test]
fn cch_2_1_a_result_without_its_versions_is_shared_and_not_stored() {
    let cache = cache(MIB, 64 * MIB);
    let mut gathering = cache.gather(&key("k"), None);
    gathering.add(&batch(0, 10), 8).unwrap();
    assert!(gathering.finish(facts(10)).is_some());
    assert!(cache.held(&key("k")).is_none());
    assert_eq!(cache.bytes(), 0);
}

#[test]
fn cch_2_4_an_entry_keeps_its_result_and_what_a_later_receipt_states() {
    let cache = cache(MIB, 64 * MIB);
    let stored = [batch(0, 10), batch(10, 5)];
    store(&cache, &key("k"), versions(&[("sales", "1")]), &stored).unwrap();
    let found = cache.held(&key("k")).unwrap();
    assert_eq!(batches(&found), stored);
    let known = &found.facts;
    assert_eq!((known.rows, known.fingerprint.as_str()), (15, "fp-15"));
    assert_eq!(known.computed_at, at(5));
    assert_eq!(known.plan_hash, "a".repeat(64));
}

#[test]
fn cch_3_3_a_lookup_finds_in_memory_what_was_gathered() {
    let cache = cache(MIB, 64 * MIB);
    let look_up = |name: &str| {
        let key = key(name);
        let mut lookup = cache.find(&key);
        let mut context = Context::from_waker(Waker::noop());
        let Poll::Ready(found) = lookup.as_mut().poll(&mut context) else {
            panic!("the memory tier answers without waiting");
        };
        found
    };
    assert!(look_up("k").is_none());
    store(&cache, &key("k"), versions(&[]), &[batch(0, 3)]).unwrap();
    assert_eq!(batches(&look_up("k").unwrap()), [batch(0, 3)]);
}

#[test]
fn cch_2_2_a_gathering_that_does_not_end_stores_nothing() {
    let cache = cache(MIB, 64 * MIB);
    let mut gathering = cache.gather(&key("k"), Some(versions(&[])));
    gathering.add(&batch(0, 10), 8).unwrap();
    assert!(cache.bytes() > 0, "what is gathered counts");
    drop(gathering);
    assert!(cache.held(&key("k")).is_none());
    assert_eq!(cache.bytes(), 0);
}

// Covers: behavior/cache.md#10
#[test]
fn cch_2_3_a_result_over_the_maximum_per_entry_is_dropped_whole() {
    let cache = cache(MIB, 64 * MIB);
    let mut gathering = cache.gather(&key("k"), Some(versions(&[])));
    assert!(gathering.add(&batch(0, 20_000), 8).is_some());
    assert!(gathering.add(&batch(0, 20_000), 8).is_none());
    assert_eq!(cache.bytes(), 0, "what was gathered is dropped at once");
    assert!(gathering.add(&batch(0, 1), 8).is_none());
    assert!(gathering.finish(facts(40_001)).is_none());
    assert!(cache.held(&key("k")).is_none());
}

// Covers: behavior/request-path.md#18b
#[test]
fn cch_2_3_a_result_of_65_mib_is_neither_stored_nor_shared_by_default() {
    let text = |mebibytes: usize| {
        let text = StringArray::from_iter_values(["x".repeat(mebibytes << 20)]);
        RecordBatch::try_from_iter([("text", Arc::new(text) as ArrayRef)]).unwrap()
    };
    let stored = cache(DEFAULT_MAX_ENTRY.bytes(), 256 * MIB);
    let shared = ReplicaCache::off(clock());
    for cache in [&stored, &shared] {
        assert!(store(cache, &key("63"), versions(&[]), &[text(63)]).is_some());
        assert!(store(cache, &key("65"), versions(&[]), &[text(65)]).is_none());
        assert!(cache.held(&key("65")).is_none());
    }
    assert_eq!((shared.entries(), shared.bytes()), (0, 0));
}

#[test]
fn cch_2_1a_the_size_of_an_entry_is_that_of_its_ipc_stream() {
    let batches = [batch(0, 1_000), batch(1_000, 1_000)];
    let mut writer =
        arrow::ipc::writer::StreamWriter::try_new(Vec::new(), &batches[0].schema()).unwrap();
    for batch in &batches {
        writer.write(batch).unwrap();
    }
    let size = u64::try_from(writer.into_inner().unwrap().len()).unwrap();
    let exact = cache(size, 64 * MIB);
    assert!(store(&exact, &key("k"), versions(&[]), &batches).is_some());
    let below = cache(size - 1, 64 * MIB);
    assert!(store(&below, &key("k"), versions(&[]), &batches).is_none());
    assert_eq!(below.bytes(), 0);
}

#[test]
fn cch_2_4a_each_batch_keeps_the_bytes_the_executor_counted() {
    let cache = cache(MIB, 64 * MIB);
    let mut gathering = cache.gather(&key("k"), Some(versions(&[])));
    gathering.add(&batch(0, 2), 111).unwrap();
    gathering.add(&batch(2, 2), 222).unwrap();
    gathering.finish(facts(4)).unwrap();
    let found = cache.held(&key("k")).unwrap();
    let bytes: Vec<u64> = found.batches.iter().map(|kept| kept.bytes).collect();
    assert_eq!(bytes, [111, 222]);
}

#[test]
fn cch_2_1_a_result_of_no_batch_is_stored() {
    let cache = cache(MIB, 64 * MIB);
    store(&cache, &key("k"), versions(&[]), &[]).unwrap();
    assert!(cache.held(&key("k")).unwrap().batches.is_empty());
    let empty = batch(0, 0);
    store(
        &cache,
        &key("e"),
        versions(&[]),
        std::slice::from_ref(&empty),
    )
    .unwrap();
    assert_eq!(batches(&cache.held(&key("e")).unwrap()), [empty]);
}

#[test]
fn rec_9_1b_two_executions_of_one_key_leave_one_entry() {
    let cache = cache(MIB, 64 * MIB);
    let first = store(&cache, &key("k"), versions(&[]), &[batch(0, 9)]).unwrap();
    let bytes = cache.bytes();
    let second = store(&cache, &key("k"), versions(&[]), &[batch(0, 9)]).unwrap();
    let found = cache.held(&key("k")).unwrap();
    assert!(
        Arc::ptr_eq(&found, &first),
        "the entry that was there stays"
    );
    assert!(!Arc::ptr_eq(&found, &second));
    drop(second);
    assert_eq!((cache.entries(), cache.bytes()), (1, bytes));
}
