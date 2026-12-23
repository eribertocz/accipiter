//! The withdrawn publications (CCH-6, SES-6.8): what they introduced is not used, and what is
//! known of them has an age.

#![cfg(test)]

mod cache_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_ports::{CacheMark, PurgeRange, ReadVersions, ResultCache, Withdrawal};
use cache_support::replicas::{INTERVAL, Replica, World, manifest};
use cache_support::{batch, clock, facts, key, versions};

/// What a plan reads, all of it known.
fn reads(pairs: &[(&str, &str)]) -> ReadVersions {
    ReadVersions {
        known: versions(pairs),
        complete: true,
    }
}

// Covers: behavior/cache.md#20, behavior/cache.md#41
#[test]
fn cch_6_1_cch_6_2_only_the_entries_of_what_a_withdrawn_publication_introduced_are_not_used() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    // The first has sales 1 and stock 1; the second changes sales.
    world.publish('b', &[("sales", "2")]);
    replica.store("of the second", &[("sales", "2")]);
    replica.store("with one of the second", &[("sales", "2"), ("stock", "1")]);
    replica.store("of the first", &[("sales", "1")]);
    replica.store("of both", &[("stock", "1")]);
    world.catalog.withdraw('b');
    assert_eq!(
        replica.refresh(),
        [Withdrawal {
            manifest_id: manifest('b'),
            removed: 2
        }]
    );
    let names = [
        "of the second",
        "with one of the second",
        "of the first",
        "of both",
    ];
    assert_eq!(replica.found(&names), ["of the first", "of both"]);
    assert_eq!(replica.cache.entries(), 2);
    // Asked again, from the publication after it that still has the version, it is not stored.
    replica.store("of the second", &[("sales", "2")]);
    assert_eq!(replica.found(&["of the second"]), [""; 0]);
}

// Covers: behavior/cache.md#21
#[test]
fn cch_6_3_a_result_in_progress_during_the_withdrawal_is_given_and_not_stored() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    world.publish('b', &[("sales", "2")]);
    let own = reads(&[("sales", "2")]);
    let began = replica.cache.mark();
    let mut gathering = replica.cache.gather(&key("k"), own.stored().cloned());
    gathering.add(&batch(0, 3), 8).unwrap();
    assert!(replica.cache.may_share(&own, began));
    world.catalog.withdraw('b');
    assert_eq!(replica.refresh().len(), 1);
    assert!(!replica.cache.may_share(&own, began), "REC-9.1a");
    assert!(
        replica
            .cache
            .may_share(&reads(&[("sales", "1")]), CacheMark::default())
    );
    assert!(gathering.finish(facts(3)).is_some(), "its request has it");
    assert!(replica.find("k").is_none());
}

#[test]
fn cch_6_4_each_withdrawal_is_told_once_by_each_replica() {
    let world = World::of(2);
    world.publish('b', &[("sales", "2")]);
    world.replicas[0].store("k", &[("sales", "2")]);
    world.catalog.withdraw('b');
    let removed = |replica: &Replica| {
        let told = replica.refresh();
        told.iter().map(|told| told.removed).collect::<Vec<_>>()
    };
    assert_eq!(removed(&world.replicas[0]), [1]);
    assert_eq!(removed(&world.replicas[1]), [0]);
    assert_eq!(removed(&world.replicas[0]), [0; 0]);
}

// Covers: behavior/cache.md#40
#[test]
fn cch_6_3a_a_replica_starts_without_the_cache_until_it_knows_every_withdrawal() {
    let world = World::of(0);
    world.publish('b', &[("sales", "2")]);
    world.publish('c', &[("stock", "7")]);
    world.catalog.withdraw('b');
    world.catalog.withdraw('c');
    world.catalog.manifests_fail.store(true, Ordering::SeqCst);
    let replica = Replica::start(&world.durable, &world.catalog, clock());
    replica.store("k", &[("sales", "1")]);
    assert_eq!(replica.refresh(), []);
    replica.store("k", &[("sales", "1")]);
    assert_eq!(
        (replica.cache.entries(), replica.found(&["k"]).len()),
        (0, 0)
    );
    world.catalog.manifests_fail.store(false, Ordering::SeqCst);
    replica.refresh();
    replica.store("k", &[("sales", "1")]);
    replica.store("withdrawn", &[("stock", "7")]);
    assert_eq!(replica.found(&["k", "withdrawn"]), ["k"]);
}

// Covers: behavior/cache.md#47
#[test]
fn cch_6_3a_without_the_catalog_the_cache_serves_for_less_than_two_intervals() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    replica.store("k", &[("sales", "1")]);
    world.catalog.fails.store(true, Ordering::SeqCst);
    replica.clock.advance(INTERVAL);
    replica.refresh();
    assert_eq!(replica.found(&["k"]), ["k"]);
    replica.clock.advance(INTERVAL);
    assert_eq!(replica.found(&["k"]), [""; 0], "looked at in each lookup");
    replica.refresh();
    replica.store("another", &[("sales", "1")]);
    assert_eq!(replica.found(&["k", "another"]), [""; 0]);
    // The entries stayed: once the catalog answers they are used again.
    world.catalog.fails.store(false, Ordering::SeqCst);
    replica.refresh();
    assert_eq!(replica.found(&["k", "another"]), ["k"]);
}

#[test]
fn cch_6_3a_a_version_stays_withdrawn_while_a_later_publication_has_it() {
    let world = World::of(1);
    world.publish('b', &[("sales", "2")]);
    world.catalog.withdraw('b');
    // The later publication, which is not withdrawn, still has sales 2, long after nobody can pin
    // the one that introduced it.
    let started = Replica::start(&world.durable, &world.catalog, clock());
    for replica in [&world.replicas[0], &started] {
        for _ in 0..3 {
            replica.refresh();
            replica.store("k", &[("sales", "2"), ("stock", "9")]);
            assert_eq!(replica.found(&["k"]), [""; 0]);
            replica.clock.advance(Duration::from_hours(24 * 365));
        }
    }
}

#[test]
fn cch_6_3a_without_its_marker_a_publication_leaves_the_set() {
    let world = World::of(1);
    world.publish('b', &[("sales", "2")]);
    world.catalog.withdraw('b');
    let replica = &world.replicas[0];
    assert_eq!(replica.refresh().len(), 1);
    replica.store("k", &[("sales", "2")]);
    assert_eq!(replica.found(&["k"]), [""; 0]);
    world.catalog.withdrawn.lock().unwrap().clear();
    assert_eq!(replica.refresh(), []);
    replica.store("k", &[("sales", "2")]);
    assert_eq!(replica.found(&["k"]), ["k"]);
}

// Covers: behavior/cache.md#40
#[test]
fn cch_6_3a_a_manifest_that_is_gone_stops_only_the_replicas_that_never_read_it() {
    let world = World::of(1);
    world.publish('b', &[("sales", "2")]);
    world.catalog.withdraw('b');
    let knows = &world.replicas[0];
    assert_eq!(knows.refresh().len(), 1);
    let manifests = std::mem::take(&mut *world.catalog.introduced.lock().unwrap());
    // Whether the publication can still be pinned is written only in what is gone.
    let started = Replica::start(&world.durable, &world.catalog, clock());
    for _ in 0..3 {
        for replica in [knows, &started] {
            replica.clock.advance(INTERVAL);
            assert_eq!(replica.refresh(), []);
            replica.store("other", &[("sales", "1")]);
            replica.store("withdrawn", &[("sales", "2")]);
        }
        assert_eq!(knows.found(&["other", "withdrawn"]), ["other"]);
        assert_eq!(started.found(&["other", "withdrawn"]), [""; 0]);
    }
    *world.catalog.introduced.lock().unwrap() = manifests;
    assert_eq!(started.refresh().len(), 1);
    started.store("other", &[("sales", "1")]);
    assert_eq!(started.found(&["other"]), ["other"]);
}

// Covers: behavior/cache.md#47
#[test]
fn cch_6_3a_a_new_withdrawal_whose_manifest_is_gone_leaves_the_last_set_two_intervals() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    replica.store("k", &[("sales", "1")]);
    world.catalog.withdraw('c');
    replica.clock.advance(INTERVAL);
    assert_eq!(replica.refresh(), []);
    assert_eq!(replica.found(&["k"]), ["k"]);
    replica.clock.advance(INTERVAL);
    replica.refresh();
    assert_eq!(replica.found(&["k"]), [""; 0]);
}

#[test]
fn cch_7_4_the_purge_of_a_publication_that_is_gone_covers_everything_for_who_reads_it_later() {
    let world = World::of(2);
    world.publish('b', &[("sales", "2")]);
    let purged = PurgeRange::Publication(manifest('b'));
    assert_eq!(world.replicas[0].purge(&purged).unwrap().mark, 1);
    world.catalog.introduced.lock().unwrap().clear();
    let late = &world.replicas[1];
    for replica in &world.replicas {
        replica.store("other", &[("stock", "1")]);
        replica.refresh();
    }
    assert_eq!(world.replicas[0].found(&["other"]), ["other"]);
    assert_eq!(
        late.found(&["other"]),
        [""; 0],
        "it cannot know what it covers"
    );
    late.store("other", &[("stock", "1")]);
    assert_eq!(late.found(&["other"]), ["other"], "computed after the mark");
}
