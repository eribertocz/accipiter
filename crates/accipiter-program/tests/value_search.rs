//! The search by value through the real API door of a replica over the discover fixture (DIS-9),
//! with the real compiler, the real executor, the real audit log and the real receipts. The
//! fixture declares a field of a dataset no reader sees, and one with too many values.

#![cfg(test)]

mod common;
#[path = "discover_support/fixture.rs"]
mod discover_fixture;
mod discover_support;
mod isolation_support;
mod session_pin_support;

use std::collections::BTreeSet;
use std::fs;

use common::{Scratch, stored_files};
use discover_fixture::DISCOVER;
use isolation_support::Replica;
use isolation_support::exchanges::{Answer, Call};
use serde_json::{Value, json};

/// No match.
const NONE: [[String; 3]; 0] = [];

const READER: [&str; 2] = ["accipiter:discover", "accipiter:query"];

fn replica(test: &str) -> Option<Replica> {
    Replica::start_with(test, &DISCOVER)
}

fn search(replica: &Replica, token: &str, text: &str) -> Answer {
    let body = json!({ "text": text }).to_string();
    replica.send(&Call::new("POST", "/v1/values/search", Some(token)).with_body(&body))
}

/// Each match of `answer` with its field, its dataset and its value.
fn matches(answer: &Answer) -> Vec<[String; 3]> {
    assert_eq!(answer.status, 200, "{}", answer.text());
    let found = answer.json()["matches"].as_array().unwrap().clone();
    let member = |one: &Value, name: &str| one[name].as_str().unwrap().to_owned();
    found
        .iter()
        .map(|one| ["field", "dataset", "value"].map(|name| member(one, name)))
        .collect()
}

fn zone(value: &str) -> [String; 3] {
    ["PLACES.ZONE", "PLACES", value].map(str::to_owned)
}

fn city(value: &str) -> [String; 3] {
    ["PLACES.CITY", "PLACES", value].map(str::to_owned)
}

/// Every audit record of the replica, a group read as its records.
fn records(replica: &Replica) -> Vec<Value> {
    let documents = stored_files(&replica.root).into_iter();
    let documents = documents.filter_map(|(_, bytes)| serde_json::from_slice::<Value>(&bytes).ok());
    let records = documents.flat_map(|document| match document {
        Value::Array(group) => group,
        one => vec![one],
    });
    records
        .filter(|record| record["contract"] == "accipiter.audit_record")
        .collect()
}

#[test]
fn dis_9_the_files_of_a_replica_are_read_but_its_lock() {
    let scratch = Scratch::new("value-search-files");
    let files = [
        "durable/_accipiter/lock",
        "durable/_accipiter/lock.json",
        "durable/_accipiter/readiness",
        "durable/audit/chain/1.json",
        "lock",
    ];
    for file in files {
        let path = scratch.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file).unwrap();
    }
    let read = stored_files(scratch.path()).into_iter();
    let read: BTreeSet<_> = read
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert_eq!(
        read,
        files[1..].iter().map(|&file| file.to_owned()).collect()
    );
}

// Covers: behavior/discover/search.md#4, behavior/discover/search.md#5, behavior/discover/search.md#7
#[test]
fn dis_9_4_each_reader_finds_the_values_their_row_rules_allow_and_only_those() {
    let Some(replica) = replica("value-search-rows") else {
        return;
    };
    let north = replica.token("reader-1", &READER, "NORTH");
    let south = replica.token("reader-2", &READER, "SOUTH");
    let cities = ["At 50 percent o'x", "At 50%_O'X now"].map(city);
    for _ in 0..2 {
        assert_eq!(matches(&search(&replica, &north, "n-1")), [zone("N-1")]);
        assert_eq!(matches(&search(&replica, &north, "at 50")), cities);
        assert_eq!(matches(&search(&replica, &south, "at 50")), NONE);
        assert_eq!(matches(&search(&replica, &south, "n-1")), NONE);
        assert_eq!(matches(&search(&replica, &south, "s-1")), [zone("S-1")]);
        assert_eq!(matches(&search(&replica, &north, "s-1")), NONE);
    }
    let southern = [city("Southern POTOSI")];
    assert_eq!(matches(&search(&replica, &south, "potosi")), southern);
    // The regions are in a dataset that neither sees: nothing says that it is declared.
    for text in ["north", "zz"] {
        let answer = search(&replica, &north, text);
        assert_eq!(matches(&answer), NONE);
        assert!(!answer.text().contains("AREAS"), "{}", answer.text());
    }
}

#[test]
fn dis_9_3_a_field_with_too_many_values_is_excluded_and_its_list_not_read_again() {
    let Some(replica) = replica("value-search-large") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    let lists = || {
        let records = records(&replica);
        let starts = records.iter().filter(|one| one["phase"] == "start");
        starts.count()
    };
    let mut read = Vec::new();
    for _ in 0..2 {
        let before = lists();
        let answer = search(&replica, &token, "r-0001");
        assert_eq!(matches(&answer), NONE);
        assert_eq!(answer.json()["excluded_fields"], json!(["READINGS.CODE"]));
        assert_eq!(answer.json()["may_have_more"], false);
        read.push(lists() - before);
    }
    assert_eq!(read, [3, 2]);
}

// Covers: behavior/discover/search.md#11
#[test]
fn dis_1_7a_the_text_is_sealed_and_each_list_has_its_records_and_its_receipt() {
    const TEXT: &str = "zone-marker-6620";
    let Some(replica) = replica("value-search-records") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    let marked = search(&replica, &token, TEXT);
    assert_eq!(matches(&marked), NONE);
    let refused = search(&replica, &token, &TEXT.repeat(20));
    assert_ne!(refused.status, 200);
    assert!(!refused.text().contains(TEXT), "{}", refused.text());
    let answer = search(&replica, &token, "n-1");
    assert_eq!(matches(&answer), [zone("N-1")]);
    let id = answer.json()["matches"][0]["request_id"].clone();
    let path = format!("/v1/receipts/{}", id.as_str().unwrap());
    let receipt = replica.send(&Call::new("GET", &path, Some(&token)));
    assert_eq!(receipt.status, 200, "{}", receipt.text());
    let records = records(&replica);
    let starts = records.iter().filter(|record| record["phase"] == "start");
    let lists: Vec<_> = starts.map(|record| &record["request_id"]).collect();
    let searches = records.iter().filter(|record| {
        record["asked"]["action"] == "searchValues" && !lists.contains(&&record["request_id"])
    });
    let searches: Vec<_> = searches.collect();
    assert_eq!(searches.len(), 3, "{records:?}");
    for record in searches {
        assert!(record.to_string().contains("sealed"), "{record}");
    }
    for (path, bytes) in stored_files(&replica.root) {
        let holds = bytes
            .windows(TEXT.len())
            .any(|part| part == TEXT.as_bytes());
        assert!(!holds, "the text of the user is in {}", path.display());
    }
}

#[test]
fn dis_9_6_both_scopes_are_required() {
    let Some(replica) = replica("value-search-scopes") else {
        return;
    };
    for scope in READER {
        let token = replica.token("reader-1", &[scope], "NORTH");
        assert_eq!(search(&replica, &token, "n-1").status, 403, "{scope}");
    }
}
