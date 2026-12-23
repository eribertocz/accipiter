//! The tier the replicas share, through the real API doors of two replicas (CCH-3.3, CCH-4.3):
//! what the second one answers from the entry of the first, and what both answer when the entry
//! does not verify. The replicas are those of `isolation_support`, over one work place.

#![cfg(test)]

mod cache_support;
mod discover_support;
mod isolation_support;
mod session_pin_support;

use std::path::PathBuf;
use std::time::Duration;

use accipiter_ports::{DatedEntry, ObjectKey, SharedStore};
use accipiter_storage::places::WorkPlace;
use cache_support::{READER, ask, comparable, delivered, receipt};
use isolation_support::Replica;
use isolation_support::lake::ISOLATION;
use session_pin_support::{block_on, places};

const QUERY: &str = r#"{"dimensions": ["orders.region"], "metrics": ["total_amount"]}"#;

/// The directory of the work place that the replicas of `test` share, and the place.
fn shared_place(test: &str) -> (PathBuf, &'static WorkPlace) {
    let root = std::env::temp_dir().join(format!("accipiter-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    (root.join("work"), places(&root).work())
}

/// The only entry of the shared tier, once it was written.
fn entry(work: &WorkPlace) -> DatedEntry {
    entries(work, 1).remove(0)
}

/// The entries of the shared tier, once there are `count`.
fn entries(work: &WorkPlace, count: usize) -> Vec<DatedEntry> {
    let folder = [ObjectKey::new("cache").unwrap()];
    for _ in 0..500 {
        let entries = block_on(work.recount(&folder)).unwrap();
        if entries.len() == count {
            return entries;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the tier did not have {count} entries in ten seconds");
}

/// Two replicas over one work place, their user, and the directory of that place.
fn two(test: &str) -> Option<([Replica; 2], String, PathBuf, &'static WorkPlace)> {
    let (directory, work) = shared_place(test);
    let start = |name: &str| Replica::start_shared(&format!("{test}-{name}"), &ISOLATION, work);
    let replicas = [start("first")?, start("second")?];
    let token = replicas[0].token("reader-1", &READER, "NORTH");
    Some((replicas, token, directory, work))
}

// Covers: behavior/cache.md#17
#[test]
fn cch_3_3_the_second_replica_answers_byte_for_byte_what_the_first_computed() {
    let Some(([first, second], token, _, work)) = two("cache-shared-found") else {
        return;
    };
    let executed = ask(&first, &token, QUERY, "json");
    entry(work);
    let found = ask(&second, &token, QUERY, "json");
    assert_eq!(
        delivered(&second, &token, &found),
        delivered(&first, &token, &executed)
    );
    let statement = receipt(&first, &token, &executed);
    let hit = receipt(&second, &token, &found);
    assert_eq!(
        (&statement["cache"], &hit["cache"]),
        (&false.into(), &true.into())
    );
    assert_eq!(hit["computed_at"], statement["computed_at"]);
    assert_eq!(comparable(hit), comparable(statement));
}

// Covers: behavior/cache.md#14
#[test]
fn cch_4_3_an_altered_entry_gives_no_data_and_the_answer_is_that_of_the_execution() {
    let Some(([first, second], token, directory, work)) = two("cache-shared-altered") else {
        return;
    };
    let executed = ask(&first, &token, QUERY, "json");
    let written = entry(work);
    let file = directory.join(written.key.as_str());
    let mut object = std::fs::read(&file).unwrap();
    let middle = object.len() / 2;
    object[middle] ^= 1;
    std::fs::write(&file, object).unwrap();
    let answer = ask(&second, &token, QUERY, "json");
    assert_eq!(receipt(&second, &token, &answer)["cache"], false);
    assert_eq!(
        delivered(&second, &token, &answer),
        delivered(&first, &token, &executed)
    );
}

#[test]
fn cch_1_2_two_users_of_different_rows_do_not_share_an_entry() {
    let Some(([first, second], north, _, work)) = two("cache-shared-users") else {
        return;
    };
    let south = second.token("reader-2", &READER, "SOUTH");
    let of_north = ask(&first, &north, QUERY, "json");
    entry(work);
    let of_south = ask(&second, &south, QUERY, "json");
    assert_eq!(receipt(&second, &south, &of_south)["cache"], false);
    assert_ne!(of_north.json()["rows"], of_south.json()["rows"]);
    let entries = entries(work, 2);
    assert_ne!(entries[0].key, entries[1].key);
    for (replica, token, executed) in [(&second, &north, &of_north), (&first, &south, &of_south)] {
        let found = ask(replica, token, QUERY, "json");
        assert_eq!(receipt(replica, token, &found)["cache"], true);
        assert_eq!(found.json()["rows"], executed.json()["rows"]);
    }
}

#[test]
fn cch_3_3_a_result_with_no_rows_is_found_by_the_second_replica() {
    let Some(([first, second], token, _, work)) = two("cache-shared-empty") else {
        return;
    };
    let none = r#"{"dimensions": ["orders.order_id"], "filter": "orders.amount > 100000"}"#;
    let executed = ask(&first, &token, none, "json");
    entry(work);
    let found = ask(&second, &token, none, "json");
    assert_eq!(receipt(&second, &token, &found)["cache"], true);
    assert_eq!(
        delivered(&second, &token, &found),
        delivered(&first, &token, &executed)
    );
}
