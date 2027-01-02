//! The tier the replicas share: what is found, what is written and what does not verify
//! (CCH-3.2 to CCH-3.5, CCH-4).

#![cfg(test)]

mod cache_support;

use std::sync::atomic::Ordering;

use accipiter_ports::{ResultCache, ResultKey};
use cache_support::events::Events;
use cache_support::shared::{Installation, Replica, found, run, settle, tier};
use cache_support::store::Behavior;
use cache_support::{MIB, batch, facts, key, key_of, store, versions};
use std::time::Duration;
use tokio::task::JoinSet;

// Covers: behavior/cache.md#17
#[test]
fn cch_3_3_what_one_replica_computes_another_finds_and_keeps_in_memory() {
    run(async {
        let installation = Installation::new();
        let stored = installation.stored("abc", 5_000).await;
        let other = installation.replica();
        let result = other.find(&key("abc")).await.unwrap();
        assert_eq!(result.facts, facts(5_007));
        assert_eq!(
            result.batches.iter().map(|kept| kept.bytes).sum::<u64>(),
            16
        );
        assert_eq!(found(&other, "abc").await, Some(stored));
        assert_eq!(installation.store.opened.load(Ordering::SeqCst), 1);
        assert!(other.held(&key("abc")).is_some());
        assert_eq!(found(&other, "abd").await, None);
        drop(result);
        other.clear();
        assert_eq!(other.bytes(), 0, "all its memory is given back");
    });
}

#[test]
fn cch_3_2_the_object_has_the_partition_the_format_and_the_key_in_its_name() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let name = installation.only_name();
        let parts: Vec<&str> = name.split('/').collect();
        assert_eq!(
            (parts[..3].join("/"), parts[4]),
            ("cache/test/1.0.0".to_owned(), "abc")
        );
        let identifier = parts[3].strip_prefix("2-").unwrap();
        assert_eq!(identifier.len(), 16);
        let digit = |character: char| matches!(character, '0'..='9' | 'a'..='f');
        assert!(identifier.chars().all(digit), "{identifier}");
    });
}

#[test]
fn cch_3_2_a_key_that_names_another_folder_stays_in_memory() {
    run(async {
        let installation = Installation::new();
        installation.stored("a/b", 10).await;
        assert_eq!(installation.store.names(), Vec::<String>::new());
        assert_eq!(found(&installation.replica(), "a/b").await, None);
        assert_eq!(installation.store.opened.load(Ordering::SeqCst), 0);
    });
}

// Covers: behavior/cache.md#12
#[test]
fn cch_4_1_an_object_of_the_shared_tier_tells_nothing() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 100).await;
        let object = installation.store.get(&installation.only_name()).unwrap();
        assert_eq!(object[..9], *b"ACCCACHE\x02");
        for told in [
            "secret", "fp-", "row 1", "aaaaaaaa", "1.0.0", "ARROW", "maybe",
        ] {
            let mut windows = object.windows(told.len());
            assert!(!windows.any(|window| window == told.as_bytes()), "{told}");
        }
    });
}

/// Asserts that `asked`, whose object was put there by hand, is a miss, is removed and is told
/// once.
async fn does_not_verify(installation: &Installation, asked: &ResultKey, name: &str) {
    let events = Events::default();
    let _guard = tracing::subscriber::set_default(events.clone());
    let told = installation.corrupt.told();
    let replica = installation.replica();
    assert!(replica.find(asked).await.is_none());
    settle().await;
    assert!(
        !installation.store.names().contains(&name.to_owned()),
        "removed"
    );
    assert_eq!(installation.corrupt.told(), told + 1);
    let discarded = "accipiter_cache_discarded_total";
    assert_eq!(events.sum(discarded, Some("shared"), Some("corrupt")), 1);
    assert!(tier(&replica).is_available(), "the store answered");
}

// Covers: behavior/cache.md#13
#[test]
fn cch_4_2_an_entry_copied_under_another_key_is_removed_and_told() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let name = installation.only_name();
        let object = installation.store.get(&name).unwrap();
        let copy = name.replace("/abc", "/abd");
        installation.store.put(&copy, object);
        does_not_verify(&installation, &key("abd"), &copy).await;
        assert!(found(&installation.replica(), "abc").await.is_some());
    });
}

// Covers: behavior/cache.md#30
#[test]
fn cch_4_2_an_entry_moved_to_another_engine_is_removed_and_told() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let name = installation.only_name();
        let object = installation.store.get(&name).unwrap();
        let moved = name.replace("/1.0.0/", "/1.0.1/");
        installation.store.put(&moved, object);
        does_not_verify(&installation, &key_of("1.0.1", "abc"), &moved).await;
    });
}

// Covers: behavior/cache.md#14
#[test]
fn cch_4_3_one_altered_byte_removes_the_entry_which_is_computed_again() {
    run(async {
        let installation = Installation::new();
        let stored = installation.stored("abc", 10).await;
        let name = installation.only_name();
        let mut object = installation.store.get(&name).unwrap();
        *object.last_mut().unwrap() ^= 1;
        installation.store.put(&name, object);
        does_not_verify(&installation, &key("abc"), &name).await;
        assert_eq!(installation.stored("abc", 10).await, stored);
        assert_eq!(found(&installation.replica(), "abc").await, Some(stored));
    });
}

// Covers: behavior/cache.md#18
// Covers: behavior/cache.md#31
#[test]
fn cch_4_4_replicas_with_other_keys_neither_read_nor_remove_nor_report_each_other() {
    run(async {
        let installation = Installation::new();
        let first = installation.stored("abc", 10).await;
        let changed = Replica {
            encryption: 2,
            ..Replica::default()
        };
        let other = installation.replica_of(changed);
        assert_eq!(found(&other, "abc").await, None);
        let second = [batch(500, 3)];
        store(&other, &key("abc"), versions(&[]), &second).unwrap();
        settle().await;
        assert_eq!(installation.store.names().len(), 2);
        let restarted = installation.replica_of(changed);
        assert_eq!(found(&restarted, "abc").await.unwrap(), second);
        assert_eq!(found(&installation.replica(), "abc").await, Some(first));
        assert_eq!(installation.corrupt.told(), 0);
        assert_eq!(installation.store.removed.load(Ordering::SeqCst), 0);
    });
}

/// The entries of 0.10.0, whose fingerprint is of another algorithm (RCP-3.4a).
// Covers: behavior/cache.md#31
#[test]
fn cch_4_2a_an_entry_of_the_format_1_is_a_miss_that_is_left_where_it_is() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let name = installation.only_name();
        let mut object = installation.store.get(&name).unwrap();
        assert_eq!(object[8], 2, "the format of an entry");
        object[8] = 1;
        installation.store.empty();
        let earlier = name.replace("/2-", "/1-");
        installation.store.put(&earlier, object);
        assert_eq!(found(&installation.replica(), "abc").await, None);
        settle().await;
        assert_eq!(installation.only_name(), earlier);
        assert_eq!(installation.corrupt.told(), 0);
        assert_eq!(installation.store.removed.load(Ordering::SeqCst), 0);
    });
}

// Covers: behavior/cache.md#29b
#[test]
fn cch_3_5_a_hundred_requests_for_one_key_read_the_store_once() {
    run(async {
        let installation = Installation::new();
        let stored = installation.stored("abc", 1_000).await;
        installation.store.behave(Behavior {
            begins_after: Duration::from_millis(20),
            ..Behavior::default()
        });
        let replica = std::sync::Arc::new(installation.replica());
        let mut requests = JoinSet::new();
        for _ in 0..100 {
            let replica = std::sync::Arc::clone(&replica);
            requests.spawn(async move { found(&replica, "abc").await });
        }
        for answer in requests.join_all().await {
            assert_eq!(answer.as_ref(), Some(&stored));
        }
        assert_eq!(installation.store.opened.load(Ordering::SeqCst), 1);
        assert_eq!(replica.entries(), 1);
    });
}

#[test]
fn cch_3_5_a_request_that_leaves_does_not_stop_the_read_of_the_others() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        installation.store.behave(Behavior {
            ends_after: Duration::from_secs(1),
            ..Behavior::default()
        });
        let replica = installation.replica();
        let left = tokio::time::timeout(Duration::from_millis(10), found(&replica, "abc")).await;
        assert!(left.is_err());
        assert!(found(&replica, "abc").await.is_some());
        assert_eq!(installation.store.opened.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn cch_3_5_an_object_larger_than_an_entry_or_than_the_memory_left_is_a_miss() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 60_000).await;
        let small = Replica {
            max_entry: 1_000,
            ..Replica::default()
        };
        let name = installation.only_name();
        let size = installation.store.get(&name).unwrap().len();
        assert!(size > (1 << 20) + 2_000, "{size}");
        assert_eq!(found(&installation.replica_of(small), "abc").await, None);
        let tight = Replica {
            max_memory: 1_000,
            ..Replica::default()
        };
        let tight = installation.replica_of(tight);
        assert_eq!(found(&tight, "abc").await, None);
        assert_eq!((tight.bytes(), installation.corrupt.told()), (0, 0));
        assert!(tier(&tight).is_available());
        assert_eq!(
            installation.store.names(),
            [name],
            "it stays for the others"
        );
    });
}

#[test]
fn cch_3_4a_at_most_eight_writes_are_pending_and_an_entry_is_written_once() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        installation.store.behave(Behavior {
            begins_after: Duration::from_millis(500),
            ..Behavior::default()
        });
        let replica = installation.replica();
        for number in 0..11 {
            let name = format!("k{number}");
            store(&replica, &key(&name), versions(&[]), &[batch(0, 5)]).unwrap();
        }
        let waiting = replica.bytes();
        settle().await;
        assert!(replica.bytes() < waiting, "what waits takes memory");
        assert_eq!(installation.store.names().len(), 8);
        let discarded = "accipiter_cache_discarded_total";
        assert_eq!(events.sum(discarded, Some("shared"), Some("pending")), 3);
        let before = installation.store.get(&installation.store.names()[0]);
        let other = installation.replica();
        store(&other, &key("k0"), versions(&[]), &[batch(0, 5)]).unwrap();
        settle().await;
        let after = installation.store.get(&installation.store.names()[0]);
        assert!(before.is_some() && before == after);
    });
}

#[test]
fn cch_3_4a_without_memory_for_the_object_it_is_not_written() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        let room = Replica {
            max_memory: 100_000,
            ..Replica::default()
        };
        let replica = installation.replica_of(room);
        store(&replica, &key("k"), versions(&[]), &[batch(0, 2_000)]).unwrap();
        settle().await;
        assert_eq!(installation.store.names(), Vec::<String>::new());
        let discarded = "accipiter_cache_discarded_total";
        assert_eq!(events.sum(discarded, Some("shared"), Some("no_room")), 1);
        assert_eq!(replica.entries(), 1);
    });
}

#[test]
fn cch_5_4b_no_entry_is_written_while_the_work_place_is_nearly_full() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        installation.store.leave_room(100);
        installation.stored("abc", 10).await;
        assert_eq!(installation.store.names(), Vec::<String>::new());
        let discarded = "accipiter_cache_discarded_total";
        assert_eq!(events.sum(discarded, Some("shared"), Some("no_room")), 1);
        installation.store.leave_room(1 << 20);
        installation.stored("abc", 10).await;
        assert_eq!(installation.store.names().len(), 1);
    });
}

#[test]
fn cch_9_1_the_lookups_of_each_tier_are_counted_apart() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let replica = installation.replica();
        for name in ["abc", "abc", "abd"] {
            drop(found(&replica, name).await);
        }
        let count = |metric: &str, tier| {
            events.sum(&format!("accipiter_cache_{metric}_total"), Some(tier), None)
        };
        assert_eq!((count("hits", "memory"), count("misses", "memory")), (1, 2));
        assert_eq!((count("hits", "shared"), count("misses", "shared")), (1, 1));
        let text = format!("{:?}", events.all());
        assert!(!text.contains("abc") && !text.contains("secret"), "{text}");
    });
}

#[test]
fn cch_2_3_an_entry_of_the_greatest_size_goes_and_comes_back() {
    run(async {
        let installation = Installation::new();
        let large = Replica {
            max_entry: 8 * MIB,
            ..Replica::default()
        };
        let stored = [batch(0, 150_000)];
        let writer = installation.replica_of(large);
        store(&writer, &key("k"), versions(&[]), &stored).unwrap();
        settle().await;
        let reader = installation.replica_of(large);
        assert_eq!(found(&reader, "k").await.unwrap(), stored);
    });
}

#[test]
fn cch_3_3_a_result_with_no_rows_goes_and_comes_back() {
    run(async {
        let installation = Installation::new();
        let writer = installation.replica();
        store(&writer, &key("none"), versions(&[]), &[]).unwrap();
        settle().await;
        assert_eq!(installation.store.names().len(), 1);
        assert_eq!(
            found(&installation.replica(), "none").await,
            Some(Vec::new())
        );
        assert_eq!(installation.corrupt.told(), 0);
    });
}

#[test]
fn cch_5_4b_the_writes_in_course_count_in_the_room_of_the_work_place() {
    run(async {
        let installation = Installation::new();
        installation.stored("k", 5).await;
        let size = installation
            .store
            .get(&installation.only_name())
            .unwrap()
            .len();
        installation.store.empty();
        installation.store.behave(Behavior {
            begins_after: Duration::from_millis(500),
            ..Behavior::default()
        });
        installation
            .store
            .leave_room(u64::try_from(size).unwrap() * 2);
        let replica = installation.replica();
        for number in 0..6 {
            let batches = [batch(0, 5), batch(5, 7)];
            let sales = versions(&[("secret.table", "secret-token")]);
            store(&replica, &key(&format!("{number}")), sales, &batches).unwrap();
        }
        settle().await;
        assert_eq!(installation.store.names().len(), 2);
    });
}
