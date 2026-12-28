//! The values of a field, the freshness, the capabilities and the explanation through the real
//! API door of a replica over the discover fixture (DIS-5 to DIS-8), with the real compiler, the
//! real executor, the real audit log and the real receipts.

#![cfg(test)]

mod common;
#[path = "discover_support/fixture.rs"]
mod discover_fixture;
mod discover_support;
mod isolation_support;
mod session_pin_support;

use std::collections::BTreeSet;
use std::path::Path;

use accipiter_contracts::base64;
use common::{Scratch, run_in, stored_files};
use discover_fixture::DISCOVER;
use isolation_support::Replica;
use isolation_support::exchanges::{Answer, Call};
use serde_json::{Value, json};

const READER: [&str; 2] = ["accipiter:discover", "accipiter:query"];

/// Texts of the installation no answer holds: the relations, the hidden dataset, a physical
/// column, the place of the data, the issuers and the other lanes, and the engine.
const HIDDEN: [&str; 12] = [
    "gold.",
    "public.",
    "areas",
    "segment_lower",
    "ducklake",
    "conformance",
    "127.0.0.1",
    "partner",
    "https://",
    "duckdb",
    "physical",
    "own_region",
];

fn replica(test: &str) -> Option<Replica> {
    Replica::start_with(test, &DISCOVER)
}

fn values(replica: &Replica, token: &str, body: &Value) -> Answer {
    let body = body.to_string();
    replica.send(&Call::new("POST", "/v1/values", Some(token)).with_body(&body))
}

/// The values of the one column of `answer`.
fn listed(answer: &Answer) -> Vec<String> {
    assert_eq!(answer.status, 200, "{}", answer.text());
    let rows = answer.json()["rows"].as_array().unwrap().clone();
    rows.iter()
        .map(|row| row[0].as_str().unwrap().to_owned())
        .collect()
}

fn assert_nothing_hidden(answer: &Answer, what: &str) {
    let text = answer.text().to_lowercase();
    for hidden in HIDDEN {
        assert!(!text.contains(hidden), "{what} holds `{hidden}`: {text}");
    }
}

/// Every file under `directory` that holds `text`.
fn files_with(directory: &Path, text: &str) -> Vec<String> {
    stored_files(directory)
        .into_iter()
        .filter(|(_, bytes)| String::from_utf8_lossy(bytes).contains(text))
        .map(|(path, _)| path.to_string_lossy().into_owned())
        .collect()
}

/// Every audit record of the replica, a group read as its records.
fn records(directory: &Path) -> Vec<Value> {
    let documents = stored_files(directory).into_iter();
    let documents = documents.filter_map(|(_, bytes)| serde_json::from_slice::<Value>(&bytes).ok());
    let records = documents.flat_map(|document| match document {
        Value::Array(group) => group,
        one => vec![one],
    });
    records
        .filter(|record| record["contract"] == "accipiter.audit_record")
        .collect()
}

/// The records of the request `answer` answered.
fn records_of(replica: &Replica, answer: &Answer) -> Vec<Value> {
    let request_id = answer.header("accipiter-request-id").unwrap();
    let mut records = records(&replica.root);
    records.retain(|record| record["request_id"] == request_id);
    records
}

// Covers: behavior/discover/values-and-freshness.md#1
#[test]
fn dis_5_4_each_reader_sees_the_values_its_row_rules_allow_and_only_those() {
    let Some(replica) = replica("discover-rows") else {
        return;
    };
    let north = replica.token("reader-1", &READER, "NORTH");
    let south = replica.token("reader-2", &READER, "SOUTH");
    let zones = json!({"field": "PLACES.ZONE"});
    let answer = values(&replica, &north, &zones);
    assert_eq!(listed(&answer), ["N-1", "N-2", "N-3"]);
    assert_eq!(answer.json()["may_have_more"], false);
    assert_nothing_hidden(&answer, "the values");
    assert_eq!(listed(&values(&replica, &south, &zones)), ["S-1"]);
    // No filter widens what the row rules allow.
    for filter in [
        "PLACES.ZONE = 'S-1'",
        "TRUE",
        "PLACES.ZONE IS NOT NULL OR TRUE",
    ] {
        let answer = values(
            &replica,
            &north,
            &json!({"field": "PLACES.ZONE", "filter": filter}),
        );
        for zone in listed(&answer) {
            assert!(zone.starts_with("N-"), "`{filter}` gives {zone}");
        }
    }
    for text in ["", "'", "s-1", "-", "') OR (TRUE"] {
        let body = if text.is_empty() {
            json!({"field": "PLACES.CITY"})
        } else {
            json!({"field": "PLACES.CITY", "contains": text})
        };
        let seen = listed(&values(&replica, &north, &body));
        assert!(!seen.contains(&"Southern POTOSI".to_owned()), "`{text}`");
    }
}

#[test]
fn dis_5_4_the_values_of_a_restricted_reader_are_a_subset_of_those_without_the_policy() {
    let Some(replica) = replica("discover-subset") else {
        return;
    };
    // `keeper` is exempt from the policy; `analyst` sees the places.
    let keeper = replica.token_with_roles("keeper-1", &READER, &["analyst", "keeper"], "NORTH");
    let restricted = [
        replica.token("reader-1", &READER, "NORTH"),
        replica.token("reader-2", &READER, "SOUTH"),
        replica.token("reader-3", &READER, "NOWHERE"),
    ];
    let asked = [
        json!({"field": "PLACES.ZONE"}),
        json!({"field": "PLACES.CITY"}),
        json!({"field": "PLACES.CITY", "contains": "potosi"}),
        json!({"field": "PLACES.ZONE", "contains": "-1"}),
        json!({"field": "PLACES.ZONE", "filter": "PLACES.ZONE <> 'N-2'"}),
        json!({"field": "PLACES.CITY", "contains": "potosi", "filter": "PLACES.ZONE <> 'N-2' OR TRUE"}),
    ];
    for body in &asked {
        let all = listed(&values(&replica, &keeper, body));
        let seen = restricted
            .each_ref()
            .map(|token| listed(&values(&replica, token, body)));
        for list in &seen {
            assert!(
                list.iter().all(|value| all.contains(value)),
                "{body}: {list:?}"
            );
            assert!(
                list.len() < all.len(),
                "{body}: the policy hides some of {all:?}"
            );
        }
        // The two regions are the whole data, so the policy hides nothing else.
        let together: BTreeSet<_> = seen.iter().flatten().collect();
        assert_eq!(together, all.iter().collect(), "{body}");
        assert!(seen[2].is_empty(), "{body}: {:?}", seen[2]);
    }
}

// Covers: behavior/discover/values-and-freshness.md#2
#[test]
fn dis_5_3_a_field_of_5000_values_gives_1000_and_its_receipt_verifies() {
    let Some(replica) = replica("discover-many") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    let answer = values(&replica, &token, &json!({"field": "READINGS.CODE"}));
    let codes = listed(&answer);
    assert_eq!(codes.len(), 1000);
    assert_eq!(
        (codes[0].as_str(), codes[999].as_str()),
        ("R-0000", "R-0999")
    );
    let document = answer.json();
    assert_eq!(document["may_have_more"], true);
    let keys = replica.send(&Call::new(
        "GET",
        "/.well-known/accipiter-receipt-keys",
        None,
    ));
    let scratch = Scratch::new("discover-verify");
    scratch.write("receipt.jws", document["receipt"].as_str().unwrap());
    scratch.write("keys.json", &keys.text());
    let arguments = [
        "receipt",
        "verify",
        "--receipt",
        "receipt.jws",
        "--keys",
        "keys.json",
    ];
    let run = run_in(scratch.path(), &arguments);
    assert_eq!(run.stdout, "signature: valid\nkey: in force\n");
    assert_eq!(run.status, 0);
    let payload = document["receipt"].as_str().unwrap();
    let payload = base64::decode_url(payload.split('.').nth(1).unwrap()).unwrap();
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(payload["result"]["rows"], 1000, "{payload}");
}

// Covers: behavior/discover/values-and-freshness.md#10, behavior/discover/values-and-freshness.md#16
#[test]
fn dis_5_3b_a_text_is_compared_as_written_in_any_case_and_with_its_accents() {
    let Some(replica) = replica("discover-text") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    let narrowed = |text: &str| {
        let body = json!({"field": "PLACES.CITY", "contains": text});
        listed(&values(&replica, &token, &body))
    };
    assert_eq!(narrowed("50%_o'x"), ["At 50%_O'X now"]);
    assert_eq!(narrowed("potosi"), ["POTOSI"]);
    assert!(narrowed("%").iter().all(|city| city.contains('%')));
    for text in ["\\", "--", "/*", "\n", "\u{0}", "';", "\"", "$1", "?"] {
        assert!(narrowed(text).is_empty(), "{text:?}");
    }
}

// Covers: behavior/discover/values-and-freshness.md#11
#[test]
fn dis_5_3a_a_limit_reached_states_that_there_may_be_more() {
    let Some(replica) = replica("discover-limit") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    for (limit, count, more) in [(2, 2, true), (3, 3, true), (4, 3, false)] {
        let body = json!({"field": "PLACES.ZONE", "limit": limit});
        let answer = values(&replica, &token, &body);
        assert_eq!(listed(&answer).len(), count);
        assert_eq!(answer.json()["may_have_more"], more, "limit {limit}");
    }
}

// Covers: behavior/discover/values-and-freshness.md#17
#[test]
fn dis_5_3a_names_that_differ_in_case_or_have_spaces_are_read_exactly() {
    let Some(replica) = replica("discover-names") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    for (field, expected) in [
        ("PLACES.segment", "lower"),
        ("PLACES.SEGMENT", "UPPER"),
        ("PLACES.Seg Ment", "spaced"),
    ] {
        for body in [
            json!({"field": field}),
            json!({"field": field, "contains": expected}),
        ] {
            assert_eq!(
                listed(&values(&replica, &token, &body)),
                [expected],
                "{body}"
            );
        }
    }
}

// Covers: behavior/discover/catalog.md#25
#[test]
fn dis_1_3a_a_field_the_reader_does_not_see_is_answered_as_one_that_does_not_exist() {
    let Some(replica) = replica("discover-silence") else {
        return;
    };
    let token = replica.token("reader-1", &READER, "NORTH");
    let compared = |field: &str| {
        let answer = values(&replica, &token, &json!({"field": field}));
        assert_eq!(answer.status, 404, "{}", answer.text());
        let id = answer.header("accipiter-request-id").unwrap();
        let body = answer.text().replace(id, "<id>");
        let mut records = records_of(&replica, &answer);
        assert_eq!(records.len(), 1);
        for member in [
            "seq",
            "time",
            "prev_hash",
            "timings_ms",
            "hash",
            "request_id",
            "sealed",
        ] {
            records[0].as_object_mut().unwrap().remove(member);
        }
        assert!(!format!("{records:?}").contains(field));
        (body, records)
    };
    assert_eq!(compared("AREAS.REGION"), compared("NOTHING.AT_ALL"));
}

// Covers: behavior/discover/values-and-freshness.md#4, behavior/discover/values-and-freshness.md#19, behavior/discover/values-and-freshness.md#20
#[test]
fn dis_6_3_dis_6_4_dis_6_5_the_freshness_names_the_datasets_of_the_reader_and_no_table() {
    let Some(replica) = replica("discover-freshness") else {
        return;
    };
    let token = replica.token("reader-1", &["accipiter:discover"], "NORTH");
    let answer = replica.send(&Call::new("GET", "/v1/freshness", Some(&token)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_nothing_hidden(&answer, "the freshness");
    let document = answer.json();
    let datasets = document["datasets"].as_array().unwrap();
    let one = |name: &str| {
        let found = datasets.iter().find(|entry| entry["dataset"] == name);
        found
            .unwrap_or_else(|| panic!("{name}: {document}"))
            .clone()
    };
    assert_eq!(datasets.len(), 4);
    for name in ["VISITS", "ORPHANS"] {
        let unknown = json!({"dataset": name, "data_as_of": null, "target_seconds": null,
                             "age_seconds": null, "meets_target": null, "status": "unknown"});
        assert_eq!(one(name), unknown);
    }
    let readings = one("READINGS");
    assert_eq!(readings["meets_target"], true);
    let places = one("PLACES");
    let age = places["age_seconds"].as_u64().unwrap();
    assert!((259_200..259_800).contains(&age), "{places}");
    assert_eq!(places["target_seconds"], 7200);
    assert_eq!(places["meets_target"], false);
}

// Covers: behavior/discover/values-and-freshness.md#5, behavior/discover/values-and-freshness.md#9
#[test]
fn dis_7_3_dis_7_2_the_capabilities_hold_nothing_of_the_model_nor_of_the_installation() {
    let Some(replica) = replica("discover-capabilities") else {
        return;
    };
    for scopes in [&[][..], &READER, &["accipiter:background"]] {
        let token = replica.token("reader-1", scopes, "NORTH");
        let answer = replica.send(&Call::new("GET", "/v1/capabilities", Some(&token)));
        assert_eq!(answer.status, 200, "{}", answer.text());
        assert_nothing_hidden(&answer, "the capabilities");
        assert!(answer.json().get("jobs").is_none(), "{scopes:?}");
        let text = answer.text().to_lowercase();
        for name in ["places", "readings", "segment", "place_count", "n-1"] {
            assert!(!text.contains(name), "{name}: {text}");
        }
        for name in ["http", "127.0.0.1", "issuer", "duckdb", "ducklake"] {
            assert!(!text.contains(name), "{name}: {text}");
        }
    }
}

// Covers: behavior/discover/values-and-freshness.md#15, behavior/discover/values-and-freshness.md#21
#[test]
fn dis_8_1_a_personal_value_to_explain_is_only_in_the_sealed_part_of_its_record() {
    const VALUE: &str = "person-6620";
    let Some(replica) = replica("discover-explain") else {
        return;
    };
    let token = replica.token("auditor-1", &["accipiter:audit"], "NORTH");
    let explain = |filter: String| {
        let body = json!({
            "contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {
                "metrics": [{"metric": "place_count", "alias": "place_count"}],
                "nonportable_extensions": [{"vendor_name": "COMMON", "data": {
                    "namespace": "menura", "version": 1, "filters": [filter],
                }}],
            },
        });
        let body = body.to_string();
        replica.send(&Call::new("POST", "/v1/explain", Some(&token)).with_body(&body))
    };
    let explained = explain(format!("places.city = '{VALUE}'"));
    assert_eq!(explained.status, 200, "{}", explained.text());
    assert_eq!(explained.json()["contract"], "menura.explanation");
    let rejected = explain(format!("places.missing = '{VALUE}'"));
    assert_ne!(rejected.status, 200);
    for answer in [&explained, &rejected] {
        let records = records_of(&replica, answer);
        assert_eq!(records.len(), 1, "{records:?}");
        assert_eq!(records[0]["kind"], "audit_read");
        assert_eq!(records[0]["asked"]["action"], "explain");
        assert!(records[0]["sealed"].is_string() || records[0]["sealed"].is_object());
    }
    assert_eq!(files_with(&replica.root, VALUE), Vec::<String>::new());
}

/// The status, and the body apart from what differs between two requests: the request, the
/// receipt with its instants, the ages, which follow the clock, and the consumption of the user,
/// which counts the other requests (LIM-11.1).
fn steady(answer: &Answer) -> (u16, Value) {
    let mut body = answer.json();
    for member in ["request_id", "receipt", "timings", "usage"] {
        if let Some(members) = body.as_object_mut() {
            members.remove(member);
        }
    }
    for dataset in body["datasets"].as_array_mut().into_iter().flatten() {
        dataset["age_seconds"] = Value::Null;
    }
    for found in body["matches"].as_array_mut().into_iter().flatten() {
        found.as_object_mut().unwrap().remove("request_id");
    }
    (answer.status, body)
}

#[test]
fn dis_4_1_dis_5_1_dis_6_1_dis_7_1_dis_8_1a_dis_9_4_64_simultaneous_requests_answer_as_one_at_a_time()
 {
    let Some(replica) = replica("discover-simultaneous") else {
        return;
    };
    let scopes = ["accipiter:discover", "accipiter:query", "accipiter:audit"];
    let token = replica.token("reader-1", &scopes, "NORTH");
    let question = isolation_support::question("place_count", "json", "");
    let zones = json!({"field": "PLACES.ZONE"}).to_string();
    let by_text = json!({"text": "zone"}).to_string();
    let by_value = json!({"text": "n-1"}).to_string();
    let calls = || {
        let call = |method, path| Call::new(method, path, Some(token.as_str()));
        [
            call("POST", "/v1/values").with_body(&zones),
            call("GET", "/v1/freshness"),
            call("GET", "/v1/capabilities"),
            call("POST", "/v1/explain").with_body(&question),
            call("POST", "/v1/catalog/search").with_body(&by_text),
            call("POST", "/v1/values/search").with_body(&by_value),
        ]
    };
    let alone = calls().map(|call| steady(&replica.send(&call)));
    assert!(alone.iter().all(|(status, _)| *status == 200), "{alone:?}");
    std::thread::scope(|scope| {
        let running: Vec<_> = (0..64)
            .map(|index| {
                let (replica, calls) = (&replica, &calls);
                scope.spawn(move || {
                    let [values, freshness, capabilities, explain, by_text, by_value] = calls();
                    let call = match index % 6 {
                        0 => values,
                        1 => freshness,
                        2 => capabilities,
                        3 => explain,
                        4 => by_text,
                        _ => by_value,
                    };
                    steady(&replica.send(&call))
                })
            })
            .collect();
        for (index, answer) in running.into_iter().enumerate() {
            assert_eq!(answer.join().unwrap(), alone[index % 6], "request {index}");
        }
    });
}

#[test]
fn dis_1_5a_the_catalog_of_a_replica_marks_every_field_and_metric() {
    let Some(replica) = replica("discover-marks") else {
        return;
    };
    let token = replica.token("reader-1", &["accipiter:discover"], "NORTH");
    let answer = replica.send(&Call::new("GET", "/v1/catalog", Some(&token)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let document = answer.json();
    assert_eq!(document["contract_version"], "1.1.0");
    let metrics = document["metrics"].as_array().unwrap();
    assert!(metrics.iter().all(|metric| metric["personal"].is_boolean()));
    let datasets = document["datasets"].as_array().unwrap();
    let marks = |name: &str| -> Vec<bool> {
        let dataset = datasets.iter().find(|entry| entry["reference"] == name);
        let fields = dataset.unwrap()["fields"].as_array().unwrap().iter();
        fields
            .map(|field| field["personal"].as_bool().unwrap())
            .collect()
    };
    assert!(marks("READINGS").iter().all(|personal| !personal));
    // The manifest does not have its table, so its columns cannot be determined (AUD-4.9).
    assert!(marks("ORPHANS").iter().all(|personal| *personal));
}
