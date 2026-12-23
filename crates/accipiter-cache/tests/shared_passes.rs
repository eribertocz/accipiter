//! The passes that keep the size of the shared tier (CCH-5.2, CCH-5.4 to CCH-5.5).

#![cfg(test)]

mod cache_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_cache::ReplicaCache;
use accipiter_ports::{Clock, UtcTimestamp};
use cache_support::at;
use cache_support::events::Events;
use cache_support::shared::{Installation, Replica, run, tier};
use cache_support::store::Behavior;

/// The start of the tests, which is that of a period.
const START: i128 = 1_795_824_000;

const PASS: &str = "cache-passes/20261128T000000Z";

const DAY: i128 = 86_400;

/// A replica whose tier has at most `max_entries` entries and `max_bytes` bytes.
fn replica(installation: &Installation, max_entries: u64, max_bytes: u64) -> ReplicaCache {
    installation.replica_of(Replica {
        max_bytes,
        max_entries,
        ..Replica::default()
    })
}

/// The folder of the entries of this replica.
async fn folder(installation: &Installation) -> String {
    installation.stored("one", 1).await;
    let name = installation.only_name();
    let folder = name.strip_suffix("one").unwrap().to_owned();
    installation.store.empty();
    folder
}

/// Puts `count` entries of 10 bytes in `folder`, each written a second after the other, the last
/// one second before `end`.
fn put(installation: &Installation, folder: &str, count: i128, end: i128) {
    for number in 0..count {
        let name = format!("{folder}{number:06}");
        let written = at(end - count + number);
        installation.store.put_at(&name, vec![0; 10], written);
    }
}

/// The entries left, without the objects of the passes.
fn entries(installation: &Installation) -> Vec<String> {
    let names = installation.store.names().into_iter();
    names.filter(|name| name.starts_with("cache/")).collect()
}

// Covers: behavior/cache.md#32
#[test]
fn cch_5_4_of_three_replicas_one_removes_the_oldest_down_to_90_percent() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 1_200, START);
        let replicas = [1, 2, 3].map(|_| replica(&installation, 1_000, 1 << 30));
        let mut waits = Vec::new();
        for replica in &replicas {
            waits.push(tier(replica).pass().await);
        }
        assert_eq!(waits, [Duration::from_mins(10); 3]);
        let left = entries(&installation);
        assert_eq!(left.len(), 900);
        assert_eq!(left[0], format!("{folder}000300"), "the oldest left first");
        assert_eq!(installation.store.removed.load(Ordering::SeqCst), 300);
        assert_eq!(
            installation.store.removing_at_most.load(Ordering::SeqCst),
            8
        );
        for replica in &replicas {
            let count = tier(replica).count().unwrap();
            assert_eq!((count.entries, count.bytes), (900, 9_000));
            assert_eq!(count.counted_at, at(START));
        }
        let result = installation.store.get(&format!("{PASS}/result")).unwrap();
        let expected = r#"{"bytes":9000,"counted_at":"2026-11-28T00:00:00.000000Z","entries":900}"#;
        assert_eq!(String::from_utf8(result).unwrap(), expected);
        // Each replica lists once in the period: the work place is counted again (CCH-5.4b).
        assert_eq!(installation.store.listed.load(Ordering::SeqCst), 3);
        let evicted = "accipiter_cache_evictions_total";
        assert_eq!(events.sum(evicted, Some("shared"), Some("space")), 300);
        assert_eq!(events.sum(evicted, Some("shared"), Some("version")), 0);
    });
}

// Covers: behavior/cache.md#19
#[test]
fn cch_5_2_the_bytes_are_kept_within_90_percent_too() {
    run(async {
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 100, START);
        tier(&replica(&installation, 1_000, 1_000)).pass().await;
        let left = entries(&installation);
        assert_eq!(
            (left.len(), left[0].as_str()),
            (90, format!("{folder}000010").as_str())
        );
    });
}

#[test]
fn cch_5_4a_folders_nobody_writes_to_and_old_passes_leave_first() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        let own = folder(&installation).await;
        let store = &installation.store;
        put(&installation, &own, 3, START - 30 * DAY);
        put(&installation, "cache/test/0.9.0/1-aa/", 3, START - 8 * DAY);
        put(&installation, "cache/test/1.0.0/1-bb/", 3, START - 8 * DAY);
        store.put_at(
            "cache/test/1.0.0/1-bb/new",
            vec![0; 10],
            at(START - 6 * DAY),
        );
        store.put_at("cache-passes/old/claim", Vec::new(), at(START - DAY - 1));
        store.put_at("cache-passes/recent/claim", Vec::new(), at(START - DAY + 1));
        let replica = replica(&installation, 1_000, 1 << 30);
        tier(&replica).pass().await;
        let left = entries(&installation);
        assert_eq!(left.len(), 7, "{left:?}");
        assert!(!left.iter().any(|name| name.contains("0.9.0")));
        assert!(store.get("cache-passes/old/claim").is_none());
        assert!(store.get("cache-passes/recent/claim").is_some());
        assert_eq!(tier(&replica).count().unwrap().entries, 7);
        let evicted = "accipiter_cache_evictions_total";
        assert_eq!(events.sum(evicted, Some("shared"), Some("version")), 3);
        assert_eq!(events.sum(evicted, Some("shared"), Some("space")), 0);
    });
}

#[test]
fn cch_5_4_a_pass_removes_20_000_entries_at_most_and_the_next_one_goes_on() {
    run(async {
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 25_000, START);
        let replica = replica(&installation, 1_000, 1 << 30);
        tier(&replica).pass().await;
        assert_eq!(entries(&installation).len(), 5_000);
        installation.clock.advance(Duration::from_mins(10));
        tier(&replica).pass().await;
        assert_eq!(entries(&installation).len(), 900);
    });
}

#[test]
fn cch_5_4_a_pass_ends_when_the_next_one_starts() {
    run(async {
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 2_000, START);
        installation.store.behave(Behavior {
            begins_after: Duration::from_secs(1),
            ..Behavior::default()
        });
        let replica = replica(&installation, 1_000, 1 << 30);
        let clock = std::sync::Arc::clone(&installation.clock);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(12)).await;
            clock.advance(Duration::from_mins(10));
        });
        assert_eq!(
            tier(&replica).pass().await,
            Duration::ZERO,
            "the next pass is due"
        );
        let left = u64::try_from(entries(&installation).len()).unwrap();
        assert!((1_900..2_000).contains(&left), "{left}");
        assert_eq!(tier(&replica).count().unwrap().entries, left);
    });
}

#[test]
fn cch_5_4_a_store_that_fails_ends_the_pass_and_states_what_remains() {
    run(async {
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 1_200, START);
        let replica = replica(&installation, 1_000, 1 << 30);
        installation.store.behave(Behavior {
            down: true,
            ..Behavior::default()
        });
        assert_eq!(tier(&replica).pass().await, Duration::from_secs(30));
        assert_eq!(tier(&replica).count(), None);
        installation.store.behave(Behavior::default());
        installation.store.refuse_removals(true);
        tier(&replica).pass().await;
        let removed = installation.store.removed.load(Ordering::SeqCst);
        assert!(removed <= 16, "{removed}");
        assert_eq!(tier(&replica).count().unwrap().entries, 1_200);
    });
}

#[test]
fn cch_5_4_the_others_wait_for_the_result_and_count_the_work_place_without_it_when_it_is_late() {
    run(async {
        let installation = Installation::new();
        let store = &installation.store;
        store.put(&format!("{PASS}/claim"), Vec::new());
        let before = br#"{"counted_at":"2026-11-27T23:50:00.000000Z","entries":5,"bytes":50}"#;
        store.put("cache-passes/20261127T235000Z/result", before.to_vec());
        let replica = installation.replica();
        assert_eq!(tier(&replica).pass().await, Duration::from_secs(30));
        assert_eq!(
            tier(&replica).count().unwrap().entries,
            5,
            "that of the last pass"
        );
        assert_eq!(store.listed.load(Ordering::SeqCst), 0);
        installation.clock.advance(Duration::from_mins(5));
        for _ in 0..3 {
            assert_eq!(tier(&replica).pass().await, Duration::from_secs(30));
        }
        assert_eq!(store.listed.load(Ordering::SeqCst), 1);
        let result = br#"{"counted_at":"2026-11-28T00:00:01.000000Z","entries":4,"bytes":40}"#;
        store.put(&format!("{PASS}/result"), result.to_vec());
        assert_eq!(tier(&replica).pass().await, Duration::from_mins(5));
        assert_eq!(
            store.listed.load(Ordering::SeqCst),
            2,
            "after the pass lowered it"
        );
        assert_eq!(tier(&replica).count().unwrap().entries, 4);
    });
}

#[test]
fn cch_5_4_a_result_that_is_not_one_tells_nothing() {
    run(async {
        let installation = Installation::new();
        installation.store.put(&format!("{PASS}/claim"), Vec::new());
        for text in [vec![b' '; 2_000], b"{}".to_vec(), Vec::new()] {
            installation.store.put(&format!("{PASS}/result"), text);
            let replica = installation.replica();
            assert_eq!(tier(&replica).pass().await, Duration::from_mins(10));
            assert_eq!(tier(&replica).count(), None);
        }
    });
}

#[test]
fn cch_5_4_the_passes_go_on_one_after_another() {
    run(async {
        let installation = Installation::new();
        let replica = installation.replica();
        let passes = tokio::spawn(std::sync::Arc::clone(tier(&replica)).keep_size());
        for period in 1..=3 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(installation.store.listed.load(Ordering::SeqCst), period);
            installation.clock.advance(Duration::from_mins(10));
            tokio::time::sleep(Duration::from_mins(10)).await;
        }
        passes.abort();
    });
}

#[test]
fn cch_5_5_a_pass_over_100_000_entries_lists_once_and_removes_without_asking() {
    run(async {
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 100_000, START);
        let replica = replica(&installation, 100_000, 1 << 40);
        tier(&replica).pass().await;
        let store = &installation.store;
        assert_eq!(entries(&installation).len(), 90_000);
        assert_eq!(store.listed.load(Ordering::SeqCst), 1);
        assert_eq!(store.removed.load(Ordering::SeqCst), 10_000);
        assert_eq!(store.opened.load(Ordering::SeqCst), 0, "no entry is read");
        assert_eq!(replica.bytes(), 0);
        let now: UtcTimestamp = installation.clock.now_utc();
        assert_eq!(tier(&replica).count().unwrap().counted_at, now);
    });
}

#[test]
fn cch_5_4_a_listing_that_fails_is_made_again_by_the_replica_that_claimed_the_pass() {
    run(async {
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 1_200, START);
        let store = &installation.store;
        let replica = replica(&installation, 1_000, 1 << 30);
        store.refuse_listings(true);
        for _ in 0..2 {
            assert_eq!(tier(&replica).pass().await, Duration::from_secs(30));
            assert!(store.get(&format!("{PASS}/claim")).is_some());
        }
        store.refuse_listings(false);
        assert_eq!(tier(&replica).pass().await, Duration::from_mins(10));
        assert_eq!(entries(&installation).len(), 900);
        assert!(store.get(&format!("{PASS}/result")).is_some());
        let listed = store.listed.load(Ordering::SeqCst);
        assert_eq!(tier(&replica).pass().await, Duration::from_mins(10));
        assert_eq!(store.listed.load(Ordering::SeqCst), listed, "it ended");
    });
}

#[test]
fn cch_5_4_a_result_that_could_not_be_written_is_written_without_listing_again() {
    run(async {
        let installation = Installation::new();
        let folder = folder(&installation).await;
        put(&installation, &folder, 1_200, START);
        let store = &installation.store;
        store.refuse_results(true);
        let replica = replica(&installation, 1_000, 1 << 30);
        assert_eq!(tier(&replica).pass().await, Duration::from_secs(30));
        assert_eq!(entries(&installation).len(), 900);
        store.refuse_results(false);
        assert_eq!(tier(&replica).pass().await, Duration::from_mins(10));
        assert!(store.get(&format!("{PASS}/result")).is_some());
        assert_eq!(store.listed.load(Ordering::SeqCst), 1);
    });
}
