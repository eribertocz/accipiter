//! The result cache of a replica through its real API door (CCH-1, CCH-2, REC-7, LIM-9.5): what a
//! hit answers, byte for byte, who receives one, what is stored and what never is, and what many
//! requests at once receive. The replica is that of `isolation_support`, over the isolation and
//! the discover fixtures.

#![cfg(test)]

#[path = "discover_support/fixture.rs"]
mod discover_fixture;
mod discover_support;
mod isolation_support;
mod session_pin_support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use accipiter_contracts::base64;
use accipiter_ports::{Clock as _, SystemClock};
use discover_fixture::DISCOVER;
use isolation_support::Replica;
use isolation_support::exchanges::{Answer, Call};
use isolation_support::lake::{Fixture, ISOLATION};
use serde_json::{Value, json};

const READER: [&str; 2] = ["accipiter:discover", "accipiter:query"];
/// The question of most tests, whose answer depends on the region of who asks.
const TOTAL: &str = r#"{"metrics": [{"metric": "total_amount", "alias": "total"}]}"#;

/// The body of the request of `query`, in `format`.
fn body(query: &str, format: &str) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {query}, "result_format": "{format}"}}"#
    )
}

fn ask(replica: &Replica, token: &str, query: &str, format: &str) -> Answer {
    let body = body(query, format);
    replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body))
}

/// The compact receipt of `answer`: in its document, or kept when the format is `arrow`.
fn compact(replica: &Replica, token: &str, answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{}", answer.text());
    let media_type = answer.header("content-type").unwrap();
    if media_type.contains("json") {
        return answer.json()["receipt"].as_str().unwrap().to_owned();
    }
    let path = format!("/v1/receipts/{}", id(answer));
    replica
        .send(&Call::new("GET", &path, Some(token)))
        .text()
        .trim()
        .to_owned()
}

/// The payload of the receipt of `answer`.
fn receipt(replica: &Replica, token: &str, answer: &Answer) -> Value {
    let compact = compact(replica, token, answer);
    let payload = base64::decode_url(compact.split('.').nth(1).unwrap()).unwrap();
    serde_json::from_slice(&payload).unwrap()
}

fn id(answer: &Answer) -> &str {
    answer.header("accipiter-request-id").unwrap()
}

/// `bytes` with every occurrence of `text` left out.
fn without(bytes: &[u8], text: &str) -> Vec<u8> {
    let mut left = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(byte) = rest.first() {
        if let Some(after) = rest.strip_prefix(text.as_bytes()) {
            rest = after;
        } else {
            left.push(*byte);
            rest = &rest[1..];
        }
    }
    left
}

/// The body of `answer` without its identifier and its signed receipt.
fn delivered(replica: &Replica, token: &str, answer: &Answer) -> Vec<u8> {
    let compact = compact(replica, token, answer);
    without(&without(&answer.body, &compact), id(answer))
}

/// What a receipt states apart from its identifier and its instants, its place in the audit log
/// and whether the result came from the cache.
fn comparable(mut receipt: Value) -> Value {
    for member in [
        "receipt_id",
        "computed_at",
        "delivered_at",
        "reference_time",
        "audit_link",
        "cache",
    ] {
        receipt.as_object_mut().unwrap().remove(member);
    }
    receipt
}

/// The questions of the request path over `fixture`: metrics, fields, filters, orders, limits,
/// several batches and no row.
fn questions(fixture: &Fixture) -> &'static [&'static str] {
    if fixture.name == ISOLATION.name {
        return &[
            TOTAL,
            r#"{"dimensions": ["orders.region"], "metrics": ["total_amount"]}"#,
            r#"{"dimensions": ["orders.order_id"], "filter": "orders.amount > 60"}"#,
            r#"{"dimensions": ["orders.order_id"], "filter": "orders.amount > 100000"}"#,
        ];
    }
    &[
        r#"{"metrics": ["place_count"]}"#,
        r#"{"dimensions": ["places.zone", "places.city"], "metrics": ["place_count"]}"#,
        r#"{"dimensions": ["places.city"], "filter": "places.zone = 'N-1'"}"#,
        r#"{"dimensions": ["readings.code"], "filter": "readings.reading_id < 900"}"#,
    ]
}

// Covers: behavior/request-path.md#26, behavior/cache.md#3
#[test]
fn cch_1_2_a_hit_answers_byte_for_byte_what_its_execution_answered() {
    for (test, fixture) in [("cache-bytes-a", ISOLATION), ("cache-bytes-b", DISCOVER)] {
        let Some(replica) = Replica::start_cached(test, &fixture) else {
            return;
        };
        let first = replica.token("reader-1", &READER, "NORTH");
        let second = replica.token("reader-9", &READER, "NORTH");
        for query in questions(&fixture) {
            for format in ["json", "arrow"] {
                replica.cache.clear();
                let executed = ask(&replica, &first, query, format);
                let statement = receipt(&replica, &first, &executed);
                assert_eq!(statement["cache"], false, "{query} in {format}");
                for token in [&second, &first] {
                    let answer = ask(&replica, token, query, format);
                    assert_eq!(
                        delivered(&replica, token, &answer),
                        delivered(&replica, &first, &executed),
                        "{query} in {format}"
                    );
                    assert_ne!(id(&answer), id(&executed));
                    let hit = receipt(&replica, token, &answer);
                    assert_eq!(hit["cache"], true, "{query} in {format}");
                    assert_eq!(hit["computed_at"], statement["computed_at"]);
                    assert_eq!(comparable(hit), comparable(statement.clone()));
                }
            }
        }
    }
}

/// What each profile receives for one question, asked three times one after the other: the
/// status, the rows and what its receipt or its error states.
fn profiles_ask(replica: &Replica, query: &str) -> Vec<(u16, Option<Value>, Value)> {
    let mut answers = Vec::new();
    for profile in &replica.profiles {
        for format in ["json", "arrow", "json"] {
            let answer = ask(replica, &profile.token, query, format);
            if answer.status != 200 {
                let mut problem = answer.json();
                problem["request_id"] = Value::Null;
                answers.push((answer.status, None, problem));
                continue;
            }
            let rows = (format == "json").then(|| answer.json()["rows"].clone());
            let receipt = receipt(replica, &profile.token, &answer);
            answers.push((answer.status, rows, comparable(receipt)));
        }
    }
    answers
}

// Covers: behavior/cache.md#2
#[test]
fn cch_1_8_every_profile_receives_with_the_cache_what_it_receives_without_it() {
    let (Some(with), Some(without)) = (
        Replica::start_cached("cache-profiles-on", &ISOLATION),
        Replica::start("cache-profiles-off"),
    ) else {
        return;
    };
    for query in [
        TOTAL,
        r#"{"metrics": ["total_quantity"]}"#,
        r#"{"dimensions": ["orders.region"], "metrics": ["total_amount"]}"#,
        r#"{"dimensions": ["orders.absent"]}"#,
    ] {
        assert_eq!(
            profiles_ask(&with, query),
            profiles_ask(&without, query),
            "{query}"
        );
    }
    assert!(with.cache.entries() > 0);
    assert_eq!((without.cache.entries(), without.cache.bytes()), (0, 0));
}

// Covers: behavior/cache.md#9
#[test]
fn cch_2_2_a_query_with_an_error_is_not_stored() {
    let Some(replica) = Replica::start_cached("cache-errors", &DISCOVER) else {
        return;
    };
    let reader = replica.token("reader-1", &READER, "NORTH");
    // An error of the compilation, and one of the execution: no worker reads that live table.
    for query in [
        r#"{"dimensions": ["visits.no"]}"#,
        r#"{"dimensions": ["visits.visit_id"]}"#,
    ] {
        for _ in 0..2 {
            let refused = ask(&replica, &reader, query, "json");
            assert_ne!(refused.status, 200, "{}", refused.text());
        }
    }
    assert_eq!((replica.cache.entries(), replica.cache.bytes()), (0, 0));
}

// Covers: behavior/cache.md#1
#[test]
fn cch_1_1_the_cache_deleted_in_the_middle_of_a_load_changes_no_answer() {
    let Some(replica) = Replica::start_cached("cache-deleted", &DISCOVER) else {
        return;
    };
    let reader = replica.token("reader-1", &READER, "NORTH");
    let query = r#"{"dimensions": ["places.zone"], "metrics": ["place_count"]}"#;
    let expected = ask(&replica, &reader, query, "json").json()["rows"].clone();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..15 {
                    let answer = ask(&replica, &reader, query, "json");
                    assert_eq!(answer.status, 200, "{}", answer.text());
                    assert_eq!(answer.json()["rows"], expected);
                }
            });
        }
        for _ in 0..30 {
            replica.cache.clear();
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}

/// The answers of `calls`, all asked at once when `together`, each without what is its own.
fn answers(replica: &Replica, calls: &[(String, &str)], together: bool) -> Vec<Vec<u8>> {
    let one = |(token, query): &(String, &str)| {
        let answer = ask(replica, token, query, "json");
        assert_eq!(answer.status, 200, "{}", answer.text());
        delivered(replica, token, &answer)
    };
    if !together {
        return calls.iter().map(one).collect();
    }
    std::thread::scope(|scope| {
        let asked: Vec<_> = calls.iter().map(|call| scope.spawn(|| one(call))).collect();
        asked
            .into_iter()
            .map(|asked| asked.join().unwrap())
            .collect()
    })
}

#[test]
fn rec_9_1_sixty_four_requests_at_once_receive_what_they_receive_one_at_a_time() {
    let (Some(alone), Some(cached), Some(uncached)) = (
        Replica::start_with("at-once-alone", &DISCOVER),
        Replica::start_cached("at-once-cached", &DISCOVER),
        Replica::start_with("at-once-uncached", &DISCOVER),
    ) else {
        return;
    };
    let calls = |replica: &Replica| -> Vec<(String, &str)> {
        (0..64)
            .map(|index| {
                let region = if index % 2 == 0 { "NORTH" } else { "SOUTH" };
                let token = replica.token(&format!("reader-{}", index % 8), &READER, region);
                (token, questions(&DISCOVER)[(index / 2) % 4])
            })
            .collect()
    };
    let expected = answers(&alone, &calls(&alone), false);
    for replica in [&cached, &uncached] {
        assert_eq!(answers(replica, &calls(replica), true), expected);
    }
    assert_eq!(uncached.cache.entries(), 0);
    assert_eq!(uncached.cache.bytes(), 0, "what was shared is given back");
}

// Covers: behavior/limits/circuit-breaker.md#2
#[test]
fn lim_9_5_a_stored_result_is_delivered_while_its_source_is_down() {
    let Some(replica) = Replica::start_cached("cache-source-down", &ISOLATION) else {
        return;
    };
    let reader = replica.token_with_roles("reader-1", &READER, &["analyst"], "NORTH");
    let first = ask(&replica, &reader, TOTAL, "json");
    let expected = delivered(&replica, &reader, &first);
    let lake = replica.root.join("lake");
    fs::rename(&lake, replica.root.join("lake-down")).unwrap();
    let other = r#"{"dimensions": ["orders.order_id"]}"#;
    let refused = ask(&replica, &reader, other, "json");
    assert_ne!(
        refused.status,
        200,
        "the source is down: {}",
        refused.text()
    );
    let second = ask(&replica, &reader, TOTAL, "json");
    assert_eq!(delivered(&replica, &reader, &second), expected);
    assert_eq!(receipt(&replica, &reader, &second)["cache"], true);
}

/// The files under `directory`, but those of the lake, that hold `bytes`.
fn files_with(directory: &Path, bytes: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|name| name == "lake") {
            continue;
        }
        if path.is_dir() {
            found.extend(files_with(&path, bytes));
        } else {
            let content = fs::read(&path).unwrap_or_default();
            if content.windows(bytes.len()).any(|window| window == bytes) {
                found.push(path.to_string_lossy().into_owned());
            }
        }
    }
    found
}

#[test]
fn cch_4_5_a_stored_result_is_in_no_file_of_the_replica() {
    let Some(replica) = Replica::start_cached("cache-files", &DISCOVER) else {
        return;
    };
    let reader = replica.token("reader-1", &READER, "NORTH");
    let query = r#"{"dimensions": ["places.zone", "places.city"]}"#;
    for _ in 0..2 {
        let answer = ask(&replica, &reader, query, "json");
        assert!(answer.text().contains("Potosí"), "{}", answer.text());
    }
    assert_eq!(replica.cache.entries(), 1);
    assert_eq!(files_with(&replica.root, "Potosí".as_bytes()), [""; 0]);
}

#[test]
fn cch_1_6_no_question_reads_the_cache_as_a_relation_or_by_its_key() {
    let Some(replica) = Replica::start_cached("cache-relation", &ISOLATION) else {
        return;
    };
    let reader = replica.token_with_roles("reader-1", &READER, &["analyst"], "NORTH");
    ask(&replica, &reader, TOTAL, "json");
    assert_eq!(replica.cache.entries(), 1);
    for name in ["cache.key", "accipiter_cache.key", "result_cache.rows"] {
        let query = format!(r#"{{"dimensions": ["{name}"]}}"#);
        let answer = ask(&replica, &reader, &query, "json");
        assert_eq!(answer.json()["code"], "E_NAME_NOT_FOUND", "{name}");
    }
    for path in ["/v1/cache", "/v1/cache/entries", "/v1/results"] {
        for method in ["GET", "POST"] {
            let answer = replica.send(&Call::new(method, path, Some(&reader)));
            assert_eq!(answer.status, 404, "{method} {path}");
        }
    }
}

#[test]
fn cch_8_1_the_values_of_a_field_use_the_result_cache() {
    let Some(replica) = Replica::start_cached("cache-values", &DISCOVER) else {
        return;
    };
    let values = |subject: &str, region: &str| {
        let token = replica.token(subject, &READER, region);
        let body = json!({"field": "PLACES.ZONE"}).to_string();
        let answer = replica.send(&Call::new("POST", "/v1/values", Some(&token)).with_body(&body));
        let receipt = receipt(&replica, &token, &answer);
        (answer.json()["rows"].clone(), receipt["cache"].clone())
    };
    let (north, stored) = values("reader-1", "NORTH");
    assert_eq!(stored, false);
    assert_eq!(values("reader-9", "NORTH"), (north.clone(), json!(true)));
    let (south, stored) = values("reader-2", "SOUTH");
    assert_eq!(stored, false);
    assert_ne!(south, north);
}

/// The rounds measured: each asks every replica once, so that a drift of the machine reaches all.
const ROUNDS: usize = 200;

/// The time of one question of `token` to `replica`.
fn timed(replica: &Replica, token: &str) -> Duration {
    let query = r#"{"dimensions": ["readings.code"], "filter": "readings.reading_id < 900"}"#;
    let clock = SystemClock::new();
    let started = clock.now_monotonic();
    assert_eq!(ask(replica, token, query, "arrow").status, 200);
    clock.now_monotonic().duration_since(started)
}

/// The median of `values`, in milliseconds.
fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.collect();
    values.sort_unstable_by(f64::total_cmp);
    values[values.len() / 2]
}

/// The whole request, by the clock of this machine: `cargo test --release -p accipiter-program
/// -p accipiter-worker --test cache -- --ignored --nocapture`. It gates nothing. The second
/// replica without a cache is the control: what it differs from the first is noise. Hits are asked
/// apart, so that until then every replica answered the same number of requests.
#[test]
#[ignore = "a measurement: its figures depend on the machine"]
fn measure_a_hit_a_miss_and_an_execution_without_a_cache() {
    let (Some(cached), Some(uncached), Some(control)) = (
        Replica::start_cached("measure-cached", &DISCOVER),
        Replica::start_with("measure-uncached", &DISCOVER),
        Replica::start_with("measure-control", &DISCOVER),
    ) else {
        return;
    };
    let replicas = [&uncached, &control, &cached];
    let tokens = replicas.map(|replica| replica.token("reader-1", &READER, "NORTH"));
    let round = |number: usize| {
        cached.cache.clear();
        let mut times = [0.0; 3];
        // Each round begins with another replica, so that none has always the same place.
        for place in 0..replicas.len() {
            let which = (number + place) % replicas.len();
            times[which] = timed(replicas[which], &tokens[which]).as_secs_f64() * 1e3;
        }
        times
    };
    let rounds: Vec<[f64; 3]> = (0..=ROUNDS).map(round).skip(1).collect();
    let hits = (0..ROUNDS).map(|_| timed(&cached, &tokens[2]).as_secs_f64() * 1e3);
    let of = |which: usize| median(rounds.iter().map(|times| times[which]));
    let over = |which: usize| median(rounds.iter().map(|times| times[which] - times[0]));
    println!(
        "median without a cache {:.2} ms, control {:.2} ms",
        of(0),
        of(1)
    );
    println!(
        "median of a miss {:.2} ms, of a hit {:.2} ms",
        of(2),
        median(hits)
    );
    println!(
        "median added in a round: control {:.2} ms, miss {:.2} ms",
        over(1),
        over(2)
    );
}
