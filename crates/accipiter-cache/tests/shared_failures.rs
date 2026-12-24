//! A shared tier that is down or slow (CCH-3.5, CCH-3.5a): no request waits longer than its two
//! limits, and after five failures none waits at all.

#![cfg(test)]

mod cache_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_cache::ReplicaCache;
use cache_support::events::Events;
use cache_support::shared::{Installation, Replica, found, run, settle, tier};
use cache_support::store::Behavior;
use cache_support::{MIB, batch, key, store, versions};
use tokio::task::JoinSet;
use tokio::time::timeout;

/// The code of the event of CCH-3.5a.
const UNAVAILABLE: &str = "ACC_CCH_SHARED_UNAVAILABLE";

const DOWN: Behavior = Behavior {
    down: true,
    begins_after: Duration::ZERO,
    ends_after: Duration::ZERO,
    misstated: 0,
    full: false,
};

/// A store that takes one second to answer.
const SLOW: Behavior = Behavior {
    down: false,
    begins_after: Duration::from_secs(1),
    ends_after: Duration::ZERO,
    misstated: 0,
    full: false,
};

const FAILURES: &str = "accipiter_cache_shared_failures_total";

/// Whether the lookup of `name` misses, once it waited more than `after` and at most a
/// millisecond more.
async fn misses_after(cache: &ReplicaCache, name: &str, after: u64) -> bool {
    let lookup = found(cache, name);
    tokio::pin!(lookup);
    let early = timeout(Duration::from_millis(after.saturating_sub(1)), &mut lookup).await;
    if early.is_ok() && after > 0 {
        return false;
    }
    let answer = match early {
        Ok(answer) => Ok(answer),
        Err(_) => timeout(Duration::from_millis(3), &mut lookup).await,
    };
    answer.is_ok_and(|answer| answer.is_none())
}

// Covers: behavior/cache.md#15
#[test]
fn cch_3_5_a_shared_tier_that_is_down_only_misses() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        installation.store.behave(DOWN);
        let replica = installation.replica();
        assert_eq!(found(&replica, "abc").await, None);
        let stored = [batch(0, 10)];
        store(&replica, &key("abc"), versions(&[]), &stored).unwrap();
        settle().await;
        assert_eq!(found(&replica, "abc").await.unwrap(), stored);
        assert_eq!(
            installation.store.created.load(Ordering::SeqCst),
            1,
            "not tried again"
        );
        assert_eq!(events.sum(FAILURES, None, None), 2);
    });
}

// Covers: behavior/cache.md#16
#[test]
fn cch_3_5_a_store_that_does_not_begin_to_answer_is_left_at_50_ms() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        installation.store.behave(SLOW);
        assert!(misses_after(&installation.replica(), "abc", 50).await);
    });
}

// Covers: behavior/cache.md#28
#[test]
fn cch_3_5_an_entry_that_does_not_arrive_in_2_s_is_a_miss() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        installation.store.behave(Behavior {
            begins_after: Duration::from_millis(40),
            ends_after: Duration::from_secs(3),
            ..Behavior::default()
        });
        let replica = installation.replica();
        assert!(misses_after(&replica, "abc", 2_000).await);
        assert_eq!(replica.bytes(), 0, "the buffer is given back");
    });
}

// Covers: behavior/cache.md#29
#[test]
fn cch_3_5a_of_a_thousand_requests_in_30_s_at_most_five_wait_and_one_event_is_recorded() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        installation.store.behave(SLOW);
        let replica = installation.replica();
        for number in 0..5 {
            assert!(misses_after(&replica, &format!("k{number}"), 50).await);
        }
        for number in 5..1_000 {
            installation.clock.advance(Duration::from_millis(30));
            assert!(misses_after(&replica, &format!("k{number}"), 0).await);
            store(
                &replica,
                &key(&format!("k{number}")),
                versions(&[]),
                &[batch(0, 1)],
            )
            .unwrap();
        }
        settle().await;
        assert_eq!(installation.store.opened.load(Ordering::SeqCst), 5);
        assert_eq!(installation.store.created.load(Ordering::SeqCst), 0);
        assert_eq!(events.outcomes(UNAVAILABLE), ["unavailable"]);
        assert!(!tier(&replica).is_available());
    });
}

/// A replica that stopped asking the store, whose pause ended.
async fn after_a_pause(installation: &Installation) -> Arc<ReplicaCache> {
    let replica = installation.replica();
    installation.store.behave(DOWN);
    for number in 0..5 {
        assert_eq!(found(&replica, &format!("k{number}")).await, None);
    }
    installation.clock.advance(Duration::from_secs(30));
    Arc::new(replica)
}

// Covers: behavior/cache.md#29a
#[test]
fn cch_3_5a_after_the_pause_one_request_tries_and_the_others_do_not_wait() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let replica = after_a_pause(&installation).await;
        installation.store.behave(SLOW);
        let opened = installation.store.opened.load(Ordering::SeqCst);
        // The requests ask for a key of their own and for the one of the request that tries.
        let mut requests = JoinSet::new();
        for number in 0..100 {
            let replica = Arc::clone(&replica);
            requests.spawn(async move {
                let name = format!("k{}", number % 50);
                timeout(Duration::from_millis(1), found(&replica, &name)).await
            });
        }
        let waited = requests.join_all().await;
        assert_eq!(waited.iter().filter(|answer| answer.is_err()).count(), 1);
        assert_eq!(installation.store.opened.load(Ordering::SeqCst), opened + 1);
        settle().await;
        assert!(
            misses_after(&replica, "abc", 0).await,
            "it failed: another pause"
        );
        installation.clock.advance(Duration::from_secs(30));
        installation.store.behave(Behavior::default());
        assert!(found(&replica, "abc").await.is_some());
        assert!(tier(&replica).is_available());
        assert_eq!(events.outcomes(UNAVAILABLE), ["unavailable", "recovered"]);
    });
}

#[test]
fn cch_3_5a_an_answer_between_failures_begins_the_count_again() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let replica = installation.replica();
        for round in 0..3 {
            installation.store.behave(DOWN);
            for number in 0..4 {
                assert_eq!(found(&replica, &format!("{round}-{number}")).await, None);
            }
            installation.store.behave(Behavior::default());
            assert_eq!(found(&replica, "none").await, None);
        }
        assert!(tier(&replica).is_available());
    });
}

#[test]
fn cch_3_5a_writes_that_are_answered_do_not_hide_reads_that_are_not() {
    run(async {
        let installation = Installation::new();
        let replica = installation.replica();
        for number in 0..5 {
            installation.store.behave(SLOW);
            let name = format!("k{number}");
            assert_eq!(found(&replica, &name).await, None);
            store(&replica, &key(&name), versions(&[]), &[batch(0, 1)]).unwrap();
            settle().await;
        }
        assert!(!tier(&replica).is_available());
    });
}

#[test]
fn cch_3_5_with_a_slow_store_64_requests_at_once_wait_the_limits_at_most_and_memory_holds() {
    run(async {
        let installation = Installation::new();
        for number in 0..64 {
            installation.stored(&format!("k{number}"), 5_000).await;
        }
        let tight = Replica {
            max_memory: 2 * MIB,
            ..Replica::default()
        };
        let slow_content = Behavior {
            begins_after: Duration::from_millis(40),
            ends_after: Duration::from_secs(1),
            ..Behavior::default()
        };
        for (behavior, limit, served) in [(SLOW, 52, false), (slow_content, 2_002, true)] {
            installation.store.behave(behavior);
            let replica = Arc::new(installation.replica_of(tight));
            let mut requests = JoinSet::new();
            for number in 0..64 {
                let replica = Arc::clone(&replica);
                requests.spawn(async move {
                    let name = format!("k{number}");
                    let lookup = timeout(Duration::from_millis(limit), found(&replica, &name));
                    let answer = lookup.await.unwrap();
                    if answer.is_none() {
                        let own = batch(0, 5_000);
                        drop(store(&replica, &key(&name), versions(&[]), &[own]));
                    }
                    assert!(replica.bytes() <= 2 * MIB, "{}", replica.bytes());
                    answer.is_some()
                });
            }
            let found = requests.join_all().await;
            assert_eq!(found.contains(&true), served);
            settle().await;
            assert!(replica.bytes() <= 2 * MIB);
        }
    });
}

#[test]
fn cch_3_5_64_requests_at_once_get_the_answers_of_one_at_a_time() {
    run(async {
        let installation = Installation::new();
        let mut stored = Vec::new();
        for number in 0..8 {
            stored.push(
                installation
                    .stored(&format!("k{number}"), 100 + number)
                    .await,
            );
        }
        let replica = Arc::new(installation.replica());
        let mut requests = JoinSet::new();
        for number in 0..64_usize {
            let replica = Arc::clone(&replica);
            requests.spawn(async move {
                let name = format!("k{}", number % 8);
                (number % 8, found(&replica, &name).await)
            });
        }
        for (number, answer) in requests.join_all().await {
            assert_eq!(answer.as_ref(), Some(&stored[number]));
        }
        assert_eq!(installation.store.opened.load(Ordering::SeqCst), 8);
    });
}

#[test]
fn cch_3_5_a_content_of_another_size_than_stated_is_a_failure_and_not_a_corrupt_entry() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        for misstated in [-1, 1] {
            installation.store.behave(Behavior {
                misstated,
                ..Behavior::default()
            });
            let replica = installation.replica();
            assert_eq!(found(&replica, "abc").await, None, "{misstated}");
            settle().await;
            assert_eq!((replica.bytes(), installation.corrupt.told()), (0, 0));
            assert_eq!(installation.store.names().len(), 1);
        }
    });
}

#[test]
fn cch_3_4_a_write_that_cannot_be_made_is_counted_and_the_result_stays_in_memory() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        let mute = Replica {
            without_randomness: true,
            ..Replica::default()
        };
        installation.store.behave(Behavior {
            full: true,
            ..Behavior::default()
        });
        for replica in [Replica::default(), mute] {
            let replica = installation.replica_of(replica);
            store(&replica, &key("abc"), versions(&[]), &[batch(0, 5)]).unwrap();
            settle().await;
            assert!(found(&replica, "abc").await.is_some());
            assert!(tier(&replica).is_available());
        }
        assert_eq!(installation.store.names(), Vec::<String>::new());
        let discarded = "accipiter_cache_discarded_total";
        assert_eq!(events.sum(discarded, Some("shared"), Some("no_room")), 1);
        assert_eq!(installation.store.created.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn cch_4_3_a_corrupt_entry_that_cannot_be_removed_gives_no_data_either() {
    run(async {
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let name = installation.only_name();
        let mut object = installation.store.get(&name).unwrap();
        object[40] ^= 1;
        installation.store.put(&name, object);
        installation.store.refuse_removals(true);
        for told in 1..=2 {
            assert_eq!(found(&installation.replica(), "abc").await, None);
            settle().await;
            assert_eq!(installation.corrupt.told(), told);
        }
    });
}

#[test]
fn cch_4_3_a_corrupt_entry_that_cannot_be_removed_is_told_and_read_once() {
    run(async {
        let events = Events::default();
        let _guard = tracing::subscriber::set_default(events.clone());
        let installation = Installation::new();
        installation.stored("abc", 10).await;
        let name = installation.only_name();
        let store_place = &installation.store;
        store_place.put(&name, vec![7; 200]);
        store_place.refuse_removals(true);
        let replica = installation.replica();
        for _ in 0..200 {
            assert_eq!(found(&replica, "abc").await, None);
        }
        settle().await;
        assert_eq!(installation.corrupt.told(), 1);
        assert_eq!(store_place.opened.load(Ordering::SeqCst), 1);
        let discarded = "accipiter_cache_discarded_total";
        assert_eq!(events.sum(discarded, Some("shared"), Some("corrupt")), 1);
        // The execution that follows takes it away once the store lets it.
        store_place.refuse_removals(false);
        replica.clear();
        store(&replica, &key("abc"), versions(&[]), &[batch(0, 5)]).unwrap();
        settle().await;
        replica.clear();
        assert_eq!(found(&replica, "abc").await, Some(vec![batch(0, 5)]));
        assert_eq!(installation.corrupt.told(), 1);
    });
}
