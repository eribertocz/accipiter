//! The cases of `spec/behavior/cache.md` that concern the shared tier.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_cache::ReplicaCache;
use accipiter_ports::{DatedEntry, ResultCache as _, SharedStore};
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::{Installation, Replica, Slowness, found, object, store};

/// Asserts that the lookup of `name` misses in less than `limit` milliseconds, which is far from the limits of CCH-3.5 and from
/// what the store is made to take.
async fn misses_within(replica: &ReplicaCache, name: &str, limit: u64) {
    let lookup = timeout(Duration::from_millis(limit), found(replica, name));
    assert_eq!(lookup.await, Ok(None), "{name}");
}

/// Case 17, and 12: the second replica finds what the first computed, and the object tells
/// nothing.
pub async fn another_replica_finds_what_one_computed(installation: &Installation) {
    store(&installation.replica(Replica::number(0)), "abc", 1_000);
    let entries = installation.wait_for(1).await;
    let second = installation.replica(Replica::number(1));
    assert_eq!(found(&second, "abc").await, Some(1_000));
    assert_eq!(second.entries(), 1);
    let content = installation.read(&entries[0].key).await;
    assert_eq!(content[..9], *b"ACCCACHE\x01");
    let mut windows = content.windows(6);
    assert!(!windows.any(|window| window == b"secret" || window == b"number"));
}

/// Cases 13 and 14: an entry copied under another key, or altered,
/// gives no data, is removed and is told once.
pub async fn what_does_not_verify_is_removed(installation: &Installation) {
    store(&installation.replica(Replica::number(0)), "abc", 1_000);
    let entries = installation.wait_for(1).await;
    let name = entries[0].key.as_str().to_owned();
    let whole = installation.read(&entries[0].key).await;
    let mut altered = whole.clone();
    altered[500] ^= 1;
    let copy = name.replace("/abc", "/abd");
    let mut told = 0;
    for (asked, name, content) in [("abd", &copy, whole), ("abc", &name, altered)] {
        installation.put(&object(name), content).await;
        let replica = installation.replica(Replica::number(1));
        assert_eq!(found(&replica, asked).await, None);
        told += 1;
        for _ in 0..500 {
            if installation.corrupt.told() == told {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(installation.corrupt.told(), told);
        assert!(
            installation
                .work()
                .open(&object(name))
                .await
                .unwrap()
                .is_none()
        );
    }
    // The execution writes it again.
    store(&installation.replica(Replica::number(0)), "abc", 1_000);
    installation.wait_for(1).await;
    let replica = installation.replica(Replica::number(2));
    assert_eq!(found(&replica, "abc").await, Some(1_000));
}

/// Case 30: an entry moved to the folder of another engine version.
pub async fn an_entry_of_another_engine_is_removed(installation: &Installation) {
    store(&installation.replica(Replica::number(0)), "abc", 10);
    let entries = installation.wait_for(1).await;
    let content = installation.read(&entries[0].key).await;
    let moved = entries[0].key.as_str().replace("/1.0.0/", "/1.0.1/");
    installation.put(&object(&moved), content).await;
    let mut key = super::key("abc");
    key.partition.engine_version = "1.0.1".to_owned();
    let replica = installation.replica(Replica::number(1));
    let found = replica.find(&key).await;
    assert!(found.is_none());
    installation.wait_for(1).await;
}

/// Cases 18 and 31: replicas with other keys neither read, remove nor report each other.
pub async fn other_keys_do_not_meet(installation: &Installation) {
    let changed = Replica {
        encryption: 2,
        ..Replica::number(1)
    };
    store(&installation.replica(Replica::number(0)), "abc", 10);
    installation.wait_for(1).await;
    let other = installation.replica(changed);
    assert_eq!(found(&other, "abc").await, None);
    store(&other, "abc", 20);
    installation.wait_for(2).await;
    assert_eq!(found(&installation.replica(changed), "abc").await, Some(20));
    let first = installation.replica(Replica::number(2));
    assert_eq!(found(&first, "abc").await, Some(10));
    assert_eq!(installation.corrupt.told(), 0);
}

/// Cases 15, 16 and 28: a store that is down, that does not begin to answer in 50 ms or that
/// does not end in 2 s is a miss, and no request waits for more.
pub async fn a_store_that_is_down_or_slow_is_a_miss(installation: &Installation) {
    store(&installation.replica(Replica::number(0)), "abc", 1_000);
    installation.wait_for(1).await;
    let slow = |begins, ends| Slowness {
        down: false,
        begins_after: Duration::from_millis(begins),
        ends_after: Duration::from_millis(ends),
    };
    let down = Slowness {
        down: true,
        ..Slowness::default()
    };
    for (slowness, limit) in [(down, 900), (slow(1_000, 0), 900), (slow(0, 9_000), 5_000)] {
        installation.stores[1].set(slowness);
        let replica = installation.replica(Replica {
            lookup: 50,
            ..Replica::number(1)
        });
        misses_within(&replica, "abc", limit).await;
        assert_eq!(replica.bytes(), 0);
    }
}

/// Cases 29, 29a and 29b: of many requests at most five wait for a store that is down; after the
/// pause one tries it; and one read serves all the requests of a key.
pub async fn a_store_that_is_down_is_left_alone(installation: &Installation) {
    let slowed = &installation.stores[1];
    store(&installation.replica(Replica::number(0)), "abc", 1_000);
    installation.wait_for(1).await;
    let opened = || slowed.opened.load(Ordering::SeqCst);
    let replica = installation.replica(Replica {
        lookup: 200,
        ..Replica::number(1)
    });
    let slow = Slowness {
        begins_after: Duration::from_secs(1),
        ..Slowness::default()
    };
    slowed.set(slow);
    for number in 0..1_000 {
        misses_within(&replica, &format!("k{number}"), 900).await;
        installation.clock.advance(Duration::from_millis(29));
    }
    assert_eq!(opened(), 5);
    installation.clock.advance(Duration::from_secs(30));
    slowed.set(Slowness::default());
    assert_eq!(found(&replica, "abc").await, Some(1_000));
    assert_eq!(opened(), 6);
    let another = installation.replica(Replica::number(1));
    let mut requests = JoinSet::new();
    for _ in 0..100 {
        let another = Arc::clone(&another);
        requests.spawn(async move { found(&another, "abc").await });
    }
    assert_eq!(requests.join_all().await, vec![Some(1_000); 100]);
    assert_eq!(opened(), 7);
}

/// Cases 32 and 19: of three replicas one removes, the oldest first, down to 90 %.
pub async fn one_replica_keeps_the_cap(installation: &Installation) {
    let within = |number| Replica {
        max_entries: 1_000,
        max_bytes: 20_000,
        ..Replica::number(number)
    };
    let writer = installation.replica(within(0));
    for number in 0..30 {
        store(&writer, &format!("k{number:02}"), 10);
        installation.wait_for(number + 1).await;
    }
    let before = installation.entries().await;
    for number in 0..3 {
        installation
            .replica(within(number))
            .shared()
            .unwrap()
            .pass()
            .await;
    }
    let left = installation.entries().await;
    let size: u64 = left.iter().map(|entry| entry.size).sum();
    let removed = before.len() - left.len();
    assert!(
        removed > 0 && size <= 18_000 && size + before[0].size > 18_000,
        "{size}"
    );
    let written = |entry: &DatedEntry| entry.written_at;
    let last_removed = before
        .iter()
        .filter(|entry| !left.contains(entry))
        .map(written)
        .max();
    assert!(
        last_removed <= left.iter().map(written).min(),
        "the oldest left"
    );
    let by: Vec<usize> = installation
        .stores
        .iter()
        .map(|store| store.removed.load(Ordering::SeqCst))
        .collect();
    assert_eq!(by, [removed, 0, 0]);
}

/// Case 46: three replicas write and one removes, for several passes, more than the work place
/// has; none believes it is full once a pass ended.
pub async fn no_replica_believes_the_work_place_is_full(installation: &Installation) {
    let within = |number| Replica {
        max_bytes: 100_000,
        ..Replica::number(number)
    };
    let replicas = [0, 1, 2].map(|number| installation.replica(within(number)));
    let mut written = 0;
    for pass in 0..6 {
        for (number, replica) in replicas.iter().enumerate() {
            assert!(!installation.stores[number].is_near_full(), "pass {pass}");
            for entry in 0..4 {
                store(replica, &format!("p{pass}-r{number}-e{entry}"), 1_200);
            }
        }
        let before = written;
        for _ in 0..500 {
            let entries = installation.entries().await;
            let of_pass = |entry: &&DatedEntry| entry.key.as_str().contains(&format!("/p{pass}-"));
            if entries.iter().filter(of_pass).count() == 12 {
                written += 12;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            written,
            before + 12,
            "each entry of the pass {pass} was written"
        );
        for replica in &replicas {
            replica.shared().unwrap().pass().await;
        }
        let size: u64 = installation
            .entries()
            .await
            .iter()
            .map(|entry| entry.size)
            .sum();
        assert!(size <= 90_000, "{size}");
        installation.clock.advance(Duration::from_mins(10));
    }
}
