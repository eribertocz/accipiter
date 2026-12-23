//! The purges (CCH-7) and the two functions of the administrator over the cache (CCH-10).

#![cfg(test)]

mod cache_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_cache::{CacheKeeper, NoPublications};
use accipiter_ports::{
    CacheAdministration, CacheMark, MemoryUsage, PurgeFailure, PurgeRange, PurgeWatch,
    ReadVersions, ResultCache, WithdrawalWatch,
};
use cache_support::replicas::{INTERVAL, Reached, Replica, World, manifest, now, poll_once, table};
use cache_support::{MIB, batch, clock, facts, key, versions};
use tokio::time::timeout;

/// One second.
const SECOND: Duration = Duration::from_secs(1);

// Covers: behavior/cache.md#22, behavior/cache.md#42, behavior/cache.md#43
#[test]
fn cch_7_4_a_purge_of_a_table_covers_its_entries_on_every_replica() {
    let world = World::of(2);
    let names = ["sales", "sales with stock", "stock", "Sales"];
    for replica in &world.replicas {
        replica.store("sales", &[("sales", "7")]);
        // A summary of sales, whose list has its base table.
        replica.store("sales with stock", &[("sales", "7"), ("stock", "7")]);
        replica.store("stock", &[("stock", "7")]);
        replica.store("Sales", &[("Sales", "7")]);
    }
    let purged = world.replicas[0].purge(&table("sales")).unwrap();
    assert_eq!((purged.mark, purged.removed_here), (1, 2));
    assert_eq!(purged.range, table("sales"));
    assert_eq!(purged.effective_everywhere_in_seconds, 60);
    assert_eq!(world.replicas[0].found(&names), ["stock", "Sales"]);
    world.replicas[1].refresh();
    assert_eq!(world.replicas[1].found(&names), ["stock", "Sales"]);
    assert_eq!(world.durable.keys(), ["cache-marks/0000000001.json"]);
    assert_eq!(
        world.durable.text("cache-marks/0000000001.json"),
        r#"{"at":"1970-01-01T00:00:00.000000Z","number":1,"range":{"range":"table","table":"sales"}}"#
    );
    // What is computed after the purge is stored again.
    world.replicas[1].store("sales", &[("sales", "7")]);
    assert_eq!(world.replicas[1].found(&["sales"]), ["sales"]);
}

#[test]
fn cch_7_1_a_purge_covers_everything_or_what_a_publication_introduced() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    world.publish('b', &[("sales", "2")]);
    replica.store("introduced", &[("sales", "2")]);
    replica.store("before", &[("sales", "1")]);
    let publication = PurgeRange::Publication(manifest('b'));
    assert_eq!(replica.purge(&publication).unwrap().removed_here, 1);
    assert_eq!(replica.found(&["introduced", "before"]), ["before"]);
    assert_eq!(replica.purge(&PurgeRange::All).unwrap().removed_here, 1);
    assert_eq!(replica.cache.entries(), 0);
    let unknown = PurgeRange::Publication(manifest('f'));
    assert_eq!(replica.purge(&unknown), Err(PurgeFailure::ManifestUnknown));
    assert_eq!(world.durable.keys().len(), 2, "no mark was written");
}

// Covers: behavior/cache.md#33
#[test]
fn cch_7_4_an_execution_that_began_before_the_purge_is_given_and_never_used_again() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    let sales = ReadVersions {
        known: versions(&[("sales", "1")]),
        complete: true,
    };
    let began = replica.cache.mark();
    let mut gathering = replica.cache.gather(&key("k"), sales.stored().cloned());
    gathering.add(&batch(0, 3), 8).unwrap();
    replica.purge(&table("sales")).unwrap();
    assert!(!replica.cache.may_share(&sales, began), "REC-9.1a");
    assert!(replica.cache.may_share(&sales, replica.cache.mark()));
    assert!(gathering.finish(facts(3)).is_some());
    assert!(replica.find("k").is_none());
}

#[test]
fn rec_9_1a_what_is_not_known_to_be_read_may_be_what_was_purged() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    let unknown = ReadVersions::default();
    let began = replica.cache.mark();
    assert!(replica.cache.may_share(&unknown, began));
    replica.purge(&table("another")).unwrap();
    assert!(!replica.cache.may_share(&unknown, began));
}

// Covers: behavior/cache.md#34
#[test]
fn cch_7_4_the_marks_of_replicas_whose_clocks_differ_have_consecutive_numbers() {
    let world = World::of(2);
    let hour = Duration::from_secs(3_600);
    world.replicas[1].clock.advance(hour);
    for replica in &world.replicas {
        replica.refresh();
        replica.store("sales", &[("sales", "1")]);
        replica.store("stock", &[("stock", "1")]);
        replica.store("other", &[("other", "1")]);
    }
    // The second does not know the first when it takes the same number.
    let marks = [(1, "sales"), (0, "stock")]
        .map(|(replica, name)| world.replicas[replica].purge(&table(name)).unwrap().mark);
    assert_eq!(marks, [1, 2]);
    for replica in &world.replicas {
        replica.refresh();
        assert_eq!(replica.found(&["sales", "stock", "other"]), ["other"]);
    }
}

// Covers: behavior/cache.md#35
#[test]
fn cch_7_3_a_replica_that_cannot_read_the_marks_stops_using_the_cache_and_empties_it() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    replica.store("k", &[("sales", "1")]);
    let reads = ReadVersions {
        known: versions(&[("sales", "1")]),
        complete: true,
    };
    let began = replica.cache.mark();
    replica.durable_fails.store(true, Ordering::SeqCst);
    for _ in 0..2 {
        replica.clock.advance(INTERVAL);
        replica.refresh();
    }
    assert_eq!(replica.found(&["k"]), ["k"], "two intervals, not more");
    replica.clock.advance(Duration::from_nanos(1));
    assert_eq!(replica.found(&["k"]), [""; 0], "looked at in each lookup");
    assert_eq!(replica.cache.entries(), 0);
    assert!(
        !replica.cache.may_share(&reads, began),
        "as old as the marks"
    );
    assert!(replica.cache.may_share(&reads, replica.cache.mark()));
    replica.store("k", &[("sales", "1")]);
    replica.durable_fails.store(false, Ordering::SeqCst);
    replica.refresh();
    assert_eq!(
        replica.found(&["k"]),
        [""; 0],
        "nothing was stored meanwhile"
    );
    replica.store("k", &[("sales", "1")]);
    assert_eq!(replica.found(&["k"]), ["k"]);
}

#[test]
fn cch_7_3_the_memory_is_emptied_even_if_nobody_asks() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    replica.store("k", &[("sales", "1")]);
    replica.durable_fails.store(true, Ordering::SeqCst);
    replica.clock.advance(INTERVAL * 3);
    replica.refresh();
    assert_eq!(replica.cache.entries(), 0);
    assert!(!replica.keeper.tidy());
    assert_eq!(replica.cache.bytes(), 0);
}

// Covers: behavior/cache.md#44
#[test]
fn cch_7_4_a_replica_that_starts_knows_the_marks_and_goes_on_with_their_numbers() {
    let world = World::of(1);
    for name in ["sales", "stock", "sales"] {
        world.replicas[0].purge(&table(name)).unwrap();
    }
    let started = Replica::start(&world.durable, &world.catalog, clock());
    let before = started.cache.mark();
    started.refresh();
    let sales = ReadVersions {
        known: versions(&[("sales", "1")]),
        complete: true,
    };
    assert_eq!(before.number, 0);
    assert!(!started.cache.may_share(&sales, before));
    assert_eq!(started.purge(&table("other")).unwrap().mark, 4);
}

#[test]
fn cch_7_4a_a_replica_reads_the_marks_once_and_then_only_the_new_ones() {
    let world = World::of(1);
    let writer = &world.replicas[0];
    for _ in 0..20 {
        writer.purge(&table("sales")).unwrap();
    }
    writer.purge(&PurgeRange::All).unwrap();
    writer.purge(&table("stock")).unwrap();
    let started = Replica::start(&world.durable, &world.catalog, clock());
    let read = |replica: &Replica| {
        let before = world.durable.reads.load(Ordering::SeqCst);
        replica.refresh();
        world.durable.reads.load(Ordering::SeqCst) - before
    };
    // Those of the last sixteen, where the last of range `all` is, and the one that is not there.
    assert_eq!(read(&started), 17);
    assert_eq!(read(&started), 1);
    writer.purge(&table("sales")).unwrap();
    assert_eq!(read(&started), 2);
    assert_eq!(started.keeper.usage().unwrap().last_mark, Some(23));
}

#[test]
fn cch_7_4a_after_a_thousand_marks_the_next_purge_is_of_everything() {
    let world = World::of(2);
    let replica = &world.replicas[0];
    for number in 1..=1_000 {
        let purged = replica.purge(&table("sales")).unwrap();
        assert_eq!((purged.mark, purged.range), (number, table("sales")));
    }
    replica.store("stock", &[("stock", "1")]);
    let purged = replica.purge(&table("sales")).unwrap();
    assert_eq!((purged.mark, &purged.range), (1_001, &PurgeRange::All));
    assert_eq!(purged.removed_here, 1);
    let after = world.replicas[1].purge(&table("sales")).unwrap();
    assert_eq!((after.mark, after.range), (1_002, table("sales")));
}

#[test]
fn cch_7_4_a_mark_that_cannot_be_read_is_not_passed_over() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    replica.store("k", &[("sales", "1")]);
    world.durable.put("cache-marks/0000000001.json", "{}");
    assert_eq!(replica.purge(&table("a")), Err(PurgeFailure::Unavailable));
    replica.clock.advance(INTERVAL * 3);
    replica.refresh();
    assert!(replica.find("k").is_none());
    let started = Replica::start(&world.durable, &world.catalog, clock());
    started.refresh();
    started.store("k", &[("sales", "1")]);
    assert!(started.find("k").is_none());
}

#[test]
fn cch_10_3_when_the_mark_cannot_be_written_only_this_replica_is_emptied() {
    let world = World::of(2);
    for replica in &world.replicas {
        replica.store("k", &[("sales", "1")]);
    }
    let failing = &world.replicas[0];
    failing.durable_fails.store(true, Ordering::SeqCst);
    let purged = failing.purge(&table("another"));
    assert_eq!(purged, Err(PurgeFailure::Unavailable));
    assert_eq!(failing.cache.entries(), 0);
    world.replicas[1].refresh();
    assert_eq!(world.replicas[1].found(&["k"]), ["k"]);
}

#[test]
fn cch_10_3_with_the_cache_off_a_purge_still_writes_its_mark() {
    let world = World::of(1);
    world.replicas[0].store("k", &[("sales", "1")]);
    let off = Replica::of(None, &world.durable, &world.catalog, clock());
    off.refresh();
    assert_eq!(off.keeper.usage(), None);
    let purged = off.purge(&table("sales")).unwrap();
    assert_eq!((purged.mark, purged.removed_here), (1, 0));
    assert_eq!(off.keeper.usage(), None);
    world.replicas[0].refresh();
    assert!(world.replicas[0].find("k").is_none());
}

#[test]
fn cch_10_1_the_usage_is_of_the_entries_that_can_be_found() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    let usage = || replica.keeper.usage().unwrap();
    let empty = usage();
    assert_eq!((empty.memory.entries, empty.last_mark), (0, Some(0)));
    replica.store("k", &[("sales", "1")]);
    replica.find("k").unwrap();
    let held = usage();
    assert_eq!(
        held.memory,
        MemoryUsage {
            entries: 1,
            bytes: replica.cache.bytes(),
            max_bytes: 256 * MIB
        }
    );
    replica.purge(&table("sales")).unwrap();
    assert_eq!((usage().memory.entries, usage().last_mark), (0, Some(1)));
    assert!(!replica.keeper.tidy());
    assert_eq!(usage().memory.bytes, 0);
}

#[test]
fn cch_7_4_a_purge_that_loses_its_number_applies_the_other_and_takes_the_next() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    replica.store("sales", &[("sales", "1")]);
    replica.store("stock", &[("stock", "1")]);
    let first = r#"{"at":"2026-12-13T12:00:00.000000Z","number":1,"range":{"range":"table","table":"stock"}}"#;
    *world.durable.rival.lock().unwrap() = Some(first.to_owned());
    let purged = replica.purge(&table("sales")).unwrap();
    assert_eq!((purged.mark, purged.removed_here), (2, 1));
    assert_eq!(replica.found(&["sales", "stock"]), [""; 0]);
    assert_eq!(world.durable.text("cache-marks/0000000001.json"), first);
}

#[test]
fn cch_7_4_after_the_last_number_nothing_is_purged_and_the_memory_is_emptied() {
    let world = World::of(1);
    let last =
        r#"{"at":"2026-12-13T12:00:00.000000Z","number":9999999999,"range":{"range":"all"}}"#;
    world.durable.put("cache-marks/9999999999.json", last);
    let replica = Replica::start(&world.durable, &world.catalog, clock());
    replica.refresh();
    replica.store("k", &[("sales", "1")]);
    assert_eq!(
        replica.purge(&table("sales")),
        Err(PurgeFailure::Unavailable)
    );
    assert_eq!(replica.cache.entries(), 0);
}

#[test]
fn cch_6_3a_without_a_catalog_no_result_is_used_and_a_purge_still_has_its_mark() {
    let world = World::of(1);
    let seen = &world.replicas[0];
    let alone = CacheKeeper::new(
        Arc::clone(&seen.cache),
        Reached::to(&world.durable),
        Arc::new(NoPublications),
        INTERVAL,
        Arc::clone(&seen.clock) as _,
    );
    seen.store("k", &[("sales", "1")]);
    seen.clock.advance(INTERVAL * 2);
    now(alone.read_purges());
    assert_eq!(now(alone.read_markers()), None);
    assert_eq!(seen.found(&["k"]), [""; 0]);
    let purged = now(alone.purge(&table("sales"))).unwrap();
    assert_eq!((purged.mark, purged.removed_here), (1, 1));
    let publication = PurgeRange::Publication(manifest('b'));
    let purged = now(alone.purge(&publication));
    assert_eq!(purged, Err(PurgeFailure::Unavailable));
    assert_eq!(world.durable.keys().len(), 1);
    let shown = format!("{alone:?}");
    assert!(shown.starts_with("CacheKeeper"), "{shown}");
}

#[test]
fn cch_7_4_requests_at_once_see_a_purge_whole_or_not_at_all() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    let names: Vec<String> = (0..16).map(|number| format!("k{number}")).collect();
    let sales = ReadVersions {
        known: versions(&[("sales", "1")]),
        complete: true,
    };
    let least = CacheMark::default();
    std::thread::scope(|scope| {
        for thread in 0..64 {
            let (names, sales) = (&names, &sales);
            scope.spawn(move || {
                for round in 0..20 {
                    let name = &names[(thread + round) % names.len()];
                    if thread == 0 {
                        replica.purge(&table("sales")).unwrap();
                        assert!(!replica.cache.may_share(sales, least));
                    }
                    let known = replica.cache.mark().number;
                    if let Some(found) = replica.find(name) {
                        // Its rows are at least the number known when its execution began.
                        assert!(found.facts.rows >= known, "{} < {known}", found.facts.rows);
                    }
                    let versions = sales.stored().cloned();
                    let mut gathering = replica.cache.gather(&key(name), versions);
                    let began = replica.cache.mark().number;
                    gathering.add(&batch(0, 1), 8).unwrap();
                    gathering.finish(facts(began)).unwrap();
                }
            });
        }
    });
    assert_eq!(replica.keeper.usage().unwrap().last_mark, Some(20));
}

// Covers: behavior/cache.md#35, behavior/cache.md#47
#[test]
fn cch_7_4b_a_catalog_that_never_answers_does_not_delay_the_marks_nor_empty_the_cache() {
    let world = World::of(2);
    let replica = &world.replicas[0];
    replica.store("k", &[("sales", "1")]);
    replica.store("purged", &[("stock", "1")]);
    world.catalog.hangs.store(true, Ordering::SeqCst);
    let mut waiting = replica.keeper.read_markers();
    for _ in 0..5 {
        replica.clock.advance(INTERVAL);
        assert!(poll_once(waiting.as_mut()).is_none());
        now(replica.keeper.read_purges());
        let usage = replica.keeper.usage().unwrap();
        assert_eq!((usage.last_mark, usage.memory.entries), (Some(0), 2));
    }
    assert_eq!(
        replica.found(&["k"]),
        [""; 0],
        "the withdrawals are not known"
    );
    world.replicas[1].purge(&table("stock")).unwrap();
    now(replica.keeper.read_purges());
    assert_eq!(replica.keeper.usage().unwrap().last_mark, Some(1));
    world.catalog.hangs.store(false, Ordering::SeqCst);
    assert!(poll_once(waiting.as_mut()).is_some());
    replica.refresh();
    assert_eq!(replica.found(&["k", "purged"]), ["k"]);
}

#[test]
fn cch_7_4b_a_publication_that_the_catalog_does_not_give_in_time_covers_everything() {
    for fails in [true, false] {
        let world = World::of(2);
        world
            .catalog
            .publish('a', versions(&[("sales", "1")]).as_slice().to_vec());
        let [writer, replica] = &world.replicas[..] else {
            panic!("two replicas");
        };
        replica.store("sales", &[("sales", "1")]);
        replica.store("stock", &[("stock", "1")]);
        let publication = PurgeRange::Publication(manifest('a'));
        writer.purge(&publication).unwrap();
        let failing = if fails {
            &world.catalog.fails
        } else {
            &world.catalog.hangs
        };
        failing.store(true, Ordering::SeqCst);
        now(async {
            let mut read = replica.keeper.read_purges();
            let early = timeout(SECOND * 14, &mut read).await;
            assert!(early.is_err(), "it still waits for the catalog");
            assert!(timeout(SECOND * 2, read).await.is_ok(), "it waits no more");
        });
        let usage = replica.keeper.usage().unwrap();
        assert_eq!((usage.last_mark, usage.memory.entries), (Some(1), 0));
        failing.store(false, Ordering::SeqCst);
        replica.refresh();
        replica.store("later", &[("stock", "1")]);
        assert_eq!(replica.found(&["later"]), ["later"]);
    }
}

#[test]
fn cch_7_4_a_purge_that_ends_late_does_not_undo_a_later_one() {
    let world = World::of(1);
    let replica = &world.replicas[0];
    world.durable.yields.store(true, Ordering::SeqCst);
    let sales = table("sales");
    let mut late = replica.keeper.purge(&sales);
    while world.durable.keys().is_empty() {
        assert!(poll_once(late.as_mut()).is_none());
    }
    now(replica.keeper.read_purges());
    let versions = versions(&[("sales", "1")]);
    let mut gathering = replica.cache.gather(&key("k"), Some(versions));
    gathering.add(&batch(0, 1), 8).unwrap();
    assert_eq!(replica.purge(&sales).unwrap().mark, 2);
    assert_eq!(now(late).unwrap().mark, 1);
    gathering.finish(facts(1)).unwrap();
    assert_eq!(replica.found(&["k"]), [""; 0]);
}
