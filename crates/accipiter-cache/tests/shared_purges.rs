//! The purges and the withdrawals in the tier the replicas share (CCH-6.1, CCH-7.3, CCH-7.4): what
//! they cover is not used and is removed when it is found, whoever puts it there.

#![cfg(test)]

mod cache_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_ports::{CacheAdministration, PurgeRange, ResultCache};
use cache_support::events::Events;
use cache_support::replicas::{INTERVAL, Replica, World, table};
use cache_support::shared::{found, run, settle};
use cache_support::store::Behavior;
use cache_support::{batch, clock, facts, key, versions};

/// The number of the last mark `replica` knows.
fn last_mark(replica: &Replica) -> Option<u64> {
    replica.keeper.usage().unwrap().last_mark
}

/// Whether `replica` finds `name`, once everything in the background ended.
async fn finds(replica: &Replica, name: &str) -> bool {
    let found = found(&replica.cache, name).await;
    settle().await;
    found.is_some()
}

/// The names of the entries of the store, without their folders.
fn names(world: &World) -> Vec<String> {
    let names = world.store().names().into_iter();
    let last = names.map(|name| name.rsplit('/').next().unwrap().to_owned());
    last.collect()
}

/// A world of `count` replicas, the first of which stored `sold` and `kept` in both tiers.
async fn stored(count: usize) -> World {
    let world = World::sharing(count);
    world.replicas[0].store("sold", &[("sales", "1"), ("stock", "1")]);
    world.replicas[0].store("kept", &[("stock", "1")]);
    settle().await;
    assert_eq!(names(&world), ["kept", "sold"]);
    world
}

fn evictions(events: &Events, reason: &str) -> u64 {
    let metric = "accipiter_cache_evictions_total";
    events.sum(metric, Some("shared"), Some(reason))
}

// Covers: behavior/cache.md#22, behavior/cache.md#36
#[test]
fn cch_7_4_an_entry_a_purge_covers_is_removed_when_it_is_found_also_if_put_back_by_hand() {
    run(async {
        let world = stored(3).await;
        let object = world.store().names().pop().unwrap();
        let bytes = world.store().get(&object).unwrap();
        world.replicas[1].purge(&table("sales")).unwrap();
        world.replicas[2].refresh();
        let started = world.start(clock());
        started.refresh();
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let replicas = [&world.replicas[1], &world.replicas[2], &started];
        for (count, replica) in (1..).zip(replicas) {
            assert!(!finds(replica, "sold").await);
            assert_eq!(names(&world), ["kept"]);
            assert_eq!(evictions(&events, "purge"), count);
            assert!(finds(replica, "kept").await);
            world.store().put(&object, bytes.clone());
        }
        let installation = world.installation.as_ref().unwrap();
        assert_eq!(installation.corrupt.told(), 0, "it is a valid entry");
    });
}

#[test]
fn cch_7_1_the_other_ranges_cover_the_shared_tier_too() {
    run(async {
        let world = stored(2).await;
        world.publish('b', &[("sales", "1")]);
        let publication = PurgeRange::Publication(cache_support::replicas::manifest('b'));
        let replica = &world.replicas[1];
        replica.purge(&publication).unwrap();
        assert!(!finds(replica, "sold").await);
        replica.purge(&PurgeRange::All).unwrap();
        assert!(!finds(replica, "kept").await);
        assert_eq!(names(&world), [""; 0]);
    });
}

// Covers: behavior/cache.md#33, behavior/cache.md#44
#[test]
fn cch_7_4_nothing_older_than_a_purge_is_used_once_the_work_place_was_emptied() {
    run(async {
        let world = stored(2).await;
        let [first, second] = &world.replicas[..] else {
            panic!("two replicas");
        };
        let sales = versions(&[("sales", "1")]);
        let mut running = first.cache.gather(&key("running"), Some(sales));
        running.add(&batch(0, 1), 8).unwrap();
        assert_eq!(second.purge(&table("sales")).unwrap().mark, 1);
        world.store().empty();
        // The first replica does not know of the purge yet, and stores what it computed.
        running.finish(facts(1)).unwrap();
        settle().await;
        assert_eq!(names(&world), ["running"]);
        assert!(!finds(second, "running").await);
        assert_eq!(names(&world), [""; 0]);
        assert_eq!(first.purge(&table("sales")).unwrap().mark, 2);
        assert!(!finds(first, "running").await);
    });
}

// Covers: behavior/cache.md#45
#[test]
fn cch_7_4_an_entry_of_a_later_mark_makes_the_replica_read_the_marks() {
    run(async {
        let world = stored(2).await;
        let [first, second] = &world.replicas[..] else {
            panic!("two replicas");
        };
        second.purge(&table("sales")).unwrap();
        second.store("newer", &[("sales", "1")]);
        settle().await;
        first.durable_fails.store(true, Ordering::SeqCst);
        for _ in 0..3 {
            assert!(!finds(first, "newer").await);
            assert_eq!(last_mark(first), Some(0));
        }
        assert!(finds(first, "sold").await, "the purge is not known yet");
        first.durable_fails.store(false, Ordering::SeqCst);
        assert!(!finds(first, "newer").await, "a miss until it is known");
        assert_eq!(last_mark(first), Some(1));
        assert!(finds(first, "newer").await);
        assert!(!finds(first, "sold").await);
        assert!(names(&world).contains(&"newer".to_owned()));
    });
}

// Covers: behavior/cache.md#20, behavior/cache.md#41
#[test]
fn cch_6_1_an_entry_of_a_withdrawn_version_is_removed_from_the_shared_tier() {
    run(async {
        let world = stored(2).await;
        world.publish('b', &[("sales", "1")]);
        world.catalog.withdraw('b');
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        // Long after its window, a publication after it still has the version.
        let started = world.start(clock());
        for replica in [&world.replicas[1], &started] {
            replica.clock.advance(Duration::from_hours(24 * 365));
            assert_eq!(replica.refresh().len(), 1);
            assert!(!finds(replica, "sold").await);
            assert!(finds(replica, "kept").await);
            replica.store("sold", &[("sales", "1")]);
            settle().await;
            assert_eq!(names(&world), ["kept"], "it is not stored again");
        }
        assert_eq!(evictions(&events, "withdrawn"), 1);
    });
}

// Covers: behavior/cache.md#35, behavior/cache.md#47
#[test]
fn cch_7_3_a_replica_that_does_not_know_the_marks_or_the_withdrawals_leaves_the_shared_tier() {
    run(async {
        for marks in [true, false] {
            let world = stored(2).await;
            let replica = &world.replicas[1];
            let fails = if marks {
                &replica.durable_fails
            } else {
                &world.catalog.fails
            };
            fails.store(true, Ordering::SeqCst);
            for _ in 0..3 {
                replica.clock.advance(INTERVAL);
                replica.refresh();
            }
            let asked = world.store().opened.load(Ordering::SeqCst);
            assert!(!finds(replica, "kept").await);
            replica.store("another", &[("stock", "1")]);
            settle().await;
            assert_eq!(world.store().opened.load(Ordering::SeqCst), asked);
            assert_eq!(names(&world), ["kept", "sold"]);
            fails.store(false, Ordering::SeqCst);
            replica.refresh();
            assert!(finds(replica, "kept").await);
        }
    });
}

#[test]
fn cch_6_3a_a_replica_that_was_told_of_nothing_does_not_ask_the_shared_tier() {
    run(async {
        let world = stored(1).await;
        let started = world.start(clock());
        assert!(!finds(&started, "kept").await);
        assert_eq!(world.store().opened.load(Ordering::SeqCst), 0);
        started.refresh();
        assert!(finds(&started, "kept").await);
    });
}

#[test]
fn cch_7_4b_a_read_in_progress_during_the_purge_gives_nothing_that_it_covers() {
    run(async {
        for ends_after in [0, 5, 10] {
            let world = stored(2).await;
            world.store().behave(Behavior {
                begins_after: Duration::from_millis(5),
                ends_after: Duration::from_millis(ends_after),
                ..Behavior::default()
            });
            let replica = &world.replicas[1];
            let cache = Arc::clone(&replica.cache);
            let asked = tokio::spawn(async move { found(&cache, "sold").await });
            tokio::time::sleep(Duration::from_millis(5)).await;
            replica.purge(&table("sales")).unwrap();
            assert_eq!(found(&replica.cache, "sold").await, None);
            asked.await.unwrap();
            assert_eq!(found(&replica.cache, "sold").await, None);
        }
    });
}

#[test]
fn cch_7_4b_what_was_read_before_the_purge_is_not_given_after_it() {
    run(async {
        let world = stored(2).await;
        let replica = &world.replicas[1];
        let sold = key("sold");
        let mut asked = replica.cache.find(&sold);
        let begun = tokio::time::timeout(Duration::ZERO, &mut asked).await;
        assert!(begun.is_err());
        // The read ends, and its request does not look at it until the purge was applied.
        settle().await;
        assert_eq!(replica.cache.entries(), 1);
        replica.purge(&table("sales")).unwrap();
        assert!(asked.await.is_none());
    });
}

#[test]
fn cch_7_4_a_covered_entry_that_cannot_be_removed_is_not_read_again_and_gives_its_place() {
    run(async {
        let world = stored(2).await;
        let replica = &world.replicas[1];
        replica.purge(&table("sales")).unwrap();
        world.store().refuse_removals(true);
        let opened = || world.store().opened.load(Ordering::SeqCst);
        assert!(!finds(replica, "sold").await);
        let asked = opened();
        assert!(!finds(replica, "sold").await);
        assert_eq!(opened(), asked);
        world.store().refuse_removals(false);
        replica.store("sold", &[("sales", "1")]);
        settle().await;
        let started = world.start(clock());
        started.refresh();
        assert!(finds(&started, "sold").await, "computed after the purge");
    });
}

#[test]
fn cch_10_1_the_usage_of_the_shared_tier_is_what_the_last_pass_left() {
    run(async {
        let world = World::of(1);
        assert_eq!(world.replicas[0].keeper.usage().unwrap().shared, None);
        let world = stored(1).await;
        let replica = &world.replicas[0];
        let usage = replica.keeper.usage().unwrap().shared.unwrap();
        assert_eq!((usage.counted, usage.available), (None, true));
        assert_eq!(usage.max_bytes, 1 << 30);
        replica.cache.shared().unwrap().pass().await;
        let usage = replica.keeper.usage().unwrap().shared.unwrap();
        let counted = usage.counted.unwrap();
        assert_eq!(counted.entries, 2);
        assert!(counted.bytes > 0);
        world.store().behave(Behavior {
            down: true,
            ..Behavior::default()
        });
        for name in ["a", "b", "c", "d", "e"] {
            assert!(!finds(replica, name).await);
        }
        assert!(!replica.keeper.usage().unwrap().shared.unwrap().available);
    });
}
