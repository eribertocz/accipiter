//! The order of eviction and the one counter of bytes (CCH-3.1, CCH-5).

#![cfg(test)]

mod cache_support;

use std::sync::Arc;
use std::time::Duration;

use accipiter_cache::{CacheSizes, ReplicaCache};
use accipiter_ports::{ByteSize, CachedResult, GatheredBatch, ResultCache, ResultGathering};
use cache_support::replicas::{Catalog, Durable, Replica, table};
use cache_support::{MIB, batch, cache, cache_at, clock, facts, key, publication, store, versions};
use proptest::prelude::*;

/// The memory `count` entries of [`put`] take, whatever the length of their names.
fn room_for(count: u64) -> u64 {
    let measured = cache(MIB, 64 * MIB);
    put(&measured, "a", "1");
    measured.bytes() * count + 100
}

/// Stores a result of 1 000 rows under `name`, of the version `token` of `sales`.
fn put(cache: &ReplicaCache, name: &str, token: &str) {
    let sales = versions(&[("sales", token)]);
    assert!(store(cache, &key(name), sales, &[batch(0, 1_000)]).is_some());
}

/// The names of `names` that the cache holds, without using them.
fn present(cache: &ReplicaCache, names: &[&'static str]) -> Vec<&'static str> {
    let held = names.iter().filter(|name| cache.held(&key(name)).is_some());
    held.copied().collect()
}

#[test]
fn cch_3_1_cch_5_2_a_full_cache_evicts_the_least_recently_used() {
    let cache = cache(MIB, room_for(3));
    for name in ["a", "b", "c"] {
        put(&cache, name, "1");
    }
    assert!(cache.held(&key("a")).is_some());
    put(&cache, "d", "1");
    assert_eq!(present(&cache, &["a", "b", "c", "d"]), ["a", "c", "d"]);
}

#[test]
fn cch_5_1_the_memory_of_what_was_purged_is_used_before_any_other_entry_leaves() {
    let sizes = CacheSizes {
        max_entry: ByteSize::new(MIB),
        max_memory: ByteSize::new(room_for(3)),
    };
    let (durable, catalog) = <(Arc<Durable>, Arc<Catalog>)>::default();
    let replica = Replica::of(Some(sizes), &durable, &catalog, clock());
    replica.refresh();
    put(&replica.cache, "a", "1");
    let stock = versions(&[("stock", "1")]);
    for name in ["b", "c"] {
        store(
            &replica.cache,
            &key(name),
            stock.clone(),
            &[batch(0, 1_000)],
        )
        .unwrap();
    }
    assert_eq!(replica.purge(&table("stock")).unwrap().removed_here, 2);
    for name in ["d", "e"] {
        put(&replica.cache, name, "1");
    }
    let names = ["a", "b", "c", "d", "e"];
    assert_eq!(present(&replica.cache, &names), ["a", "d", "e"]);
}

// Covers: behavior/cache.md#19
#[test]
fn cch_5_2_versions_no_longer_kept_leave_first() {
    let clock = clock();
    let cache = cache_at(MIB, room_for(3), Arc::clone(&clock));
    cache.pinned(&publication('a', 0, 100, &[("sales", "1")]));
    put(&cache, "old", "1");
    cache.pinned(&publication('b', 10, 1_000, &[("sales", "2")]));
    put(&cache, "x", "2");
    put(&cache, "y", "2");
    // The entry of the old version is the most recently used of the three.
    assert!(cache.held(&key("old")).is_some());
    clock.advance(Duration::from_secs(100));
    put(&cache, "z", "2");
    assert_eq!(present(&cache, &["old", "x", "y", "z"]), ["x", "y", "z"]);
}

#[test]
fn cch_5_2_the_publication_offered_is_kept_after_its_window() {
    let clock = clock();
    let cache = cache_at(MIB, room_for(2), Arc::clone(&clock));
    cache.pinned(&publication('b', 0, 100, &[("sales", "2")]));
    put(&cache, "offered", "2");
    put(&cache, "unknown", "1");
    clock.advance(Duration::from_secs(500));
    assert!(cache.held(&key("offered")).is_some());
    assert!(cache.held(&key("unknown")).is_some());
    put(&cache, "next", "2");
    assert_eq!(
        present(&cache, &["offered", "unknown", "next"]),
        ["offered", "next"]
    );
}

// Covers: behavior/cache.md#5
#[test]
fn cch_1_5_an_entry_does_not_expire_by_time() {
    let clock = clock();
    let cache = cache_at(MIB, 64 * MIB, Arc::clone(&clock));
    put(&cache, "a", "1");
    clock.advance(Duration::from_hours(30 * 24));
    assert!(cache.held(&key("a")).is_some());
}

#[test]
fn cch_5_1_with_room_no_entry_leaves_whatever_happens_to_its_version() {
    let clock = clock();
    let cache = cache_at(MIB, room_for(3), Arc::clone(&clock));
    put(&cache, "a", "1");
    put(&cache, "b", "2");
    cache.pinned(&publication('a', 0, 10, &[("sales", "3")]));
    clock.advance(Duration::from_hours(1));
    cache.pinned(&publication('b', 3_600, 7_200, &[("sales", "4")]));
    put(&cache, "c", "4");
    assert_eq!(present(&cache, &["a", "b", "c"]), ["a", "b", "c"]);
}

#[test]
fn cch_5_3_an_entry_being_delivered_is_not_evicted() {
    let cache = cache(MIB, room_for(2));
    put(&cache, "a", "1");
    let delivery = cache.held(&key("a")).unwrap();
    put(&cache, "b", "1");
    put(&cache, "c", "1");
    assert_eq!(present(&cache, &["a", "b", "c"]), ["a", "c"]);
    drop(delivery);
}

#[test]
fn cch_5_3_an_entry_that_its_first_request_still_delivers_is_not_evicted() {
    let cache = cache(MIB, room_for(3));
    let mut gathering = cache.gather(&key("a"), Some(versions(&[("sales", "1")])));
    let sending = gathering.add(&batch(0, 1_000), 8).unwrap();
    assert!(gathering.finish(facts(1_000)).is_some());
    for name in ["b", "c", "d"] {
        put(&cache, name, "1");
    }
    assert_eq!(present(&cache, &["a", "b", "c", "d"]), ["a", "c", "d"]);
    drop(sending);
    // Once its client took it, it leaves in its turn.
    put(&cache, "e", "1");
    assert_eq!(present(&cache, &["a", "c", "d", "e"]), ["c", "d", "e"]);
}

#[test]
fn cch_2_1a_without_room_after_eviction_the_gathering_is_dropped_and_goes_no_further() {
    let cache = cache(MIB, room_for(1));
    put(&cache, "a", "1");
    let delivery = cache.held(&key("a")).unwrap();
    let mut gathering = cache.gather(&key("b"), Some(versions(&[])));
    assert!(gathering.add(&batch(0, 1_000), 8).is_none());
    assert!(gathering.finish(facts(1_000)).is_none());
    assert_eq!(present(&cache, &["a", "b"]), ["a"]);
    drop(delivery);
}

/// What the property test does next.
#[derive(Debug, Clone)]
enum Step {
    Gather { slot: usize, rows: i64 },
    Finish { slot: usize },
    Drop { slot: usize },
    Hit { name: u8 },
    Deliver,
    Clear,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        8 => (0..4_usize, 0..30_000_i64).prop_map(|(slot, rows)| Step::Gather { slot, rows }),
        3 => (0..4_usize).prop_map(|slot| Step::Finish { slot }),
        1 => (0..4_usize).prop_map(|slot| Step::Drop { slot }),
        3 => (0..6_u8).prop_map(|name| Step::Hit { name }),
        3 => Just(Step::Deliver),
        1 => Just(Step::Clear),
    ]
}

/// What is in progress during the property test.
#[derive(Default)]
struct Progress {
    gatherings: [Option<Box<dyn ResultGathering>>; 4],
    handed: Vec<GatheredBatch>,
    deliveries: Vec<Arc<CachedResult>>,
}

impl Progress {
    fn run(&mut self, cache: &ReplicaCache, step: &Step) {
        match *step {
            Step::Gather { slot, rows } => {
                let begin = || cache.gather(&key(&slot.to_string()), Some(versions(&[])));
                let gathering = self.gatherings[slot].get_or_insert_with(begin);
                self.handed.extend(gathering.add(&batch(0, rows), 8));
            }
            Step::Finish { slot } => {
                let ended = self.gatherings[slot].take();
                self.deliveries
                    .extend(ended.and_then(|gathering| gathering.finish(facts(1))));
            }
            Step::Drop { slot } => self.gatherings[slot] = None,
            Step::Hit { name } => self.deliveries.extend(cache.held(&key(&name.to_string()))),
            Step::Deliver => {
                self.handed.clear();
                self.deliveries.pop();
            }
            Step::Clear => cache.clear(),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn cch_3_1_the_counter_never_exceeds_the_cap_and_ends_at_zero(
        steps in proptest::collection::vec(step(), 1..60),
        cap in 200_000..3_000_000_u64,
    ) {
        let cache = cache(cap.min(MIB), cap);
        let mut progress = Progress::default();
        for step in &steps {
            progress.run(&cache, step);
            prop_assert!(cache.bytes() <= cap);
        }
        drop(progress);
        cache.clear();
        prop_assert_eq!(cache.bytes(), 0);
    }
}
