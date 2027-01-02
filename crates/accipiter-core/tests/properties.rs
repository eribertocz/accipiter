//! The determinism and isolation properties of ENG-5.6, on generated requests run through the
//! data request path with the test implementations of `query_support`, the test clock and the
//! seeded randomness (ENG-4.1, TST-2.4; test case 2b of `standards.md`).
//!
//! A response is every item the stream delivers, each in bytes: a batch as an Arrow IPC stream,
//! the receipt as its text, an error as its JSON document; or the error document of a request
//! refused before its stream. An audit record is the full rendering of the event the in-memory
//! audit log received.

#![cfg(test)]

mod query_support;

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_core::ResultItem;
use accipiter_ports::{Identity, Subject};
use arrow::ipc::writer::StreamWriter;
use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence};
use query_support::{Behavior, Harness, drain, identity, query_body, request};

/// At least 256 cases in every run, and each failing input kept beside the crate's sources as a
/// regression case (ENG-5.6).
fn config() -> Config {
    Config {
        cases: 256,
        failure_persistence: Some(Box::new(FileFailurePersistence::SourceParallel(
            "proptest-regressions",
        ))),
        ..Config::default()
    }
}

/// One generated request: the members its body adds to the `query` form, and the batches the
/// data store gives it. The values stay small enough that the sum the test fingerprint keeps
/// cannot overflow.
#[derive(Debug, Clone)]
struct Generated {
    members: String,
    batches: Vec<Vec<i64>>,
}

/// How long each test implementation takes, in milliseconds: limits, models, compiler, executor
/// and receipts.
type Paces = [u64; 5];

fn generated() -> impl Strategy<Value = Generated> {
    let reference_time = prop_oneof![
        Just(String::new()),
        Just(r#", "reference_time": "2027-01-10T12:00:00Z""#.to_owned()),
        Just(r#", "reference_time": "2026-12-31T23:59:59+01:00""#.to_owned()),
    ];
    let result_format = prop_oneof![
        Just(String::new()),
        Just(r#", "result_format": "json""#.to_owned()),
        Just(r#", "result_format": "arrow""#.to_owned()),
    ];
    let time_zone = prop_oneof![
        Just(String::new()),
        Just(r#", "time_zone": "UTC""#.to_owned()),
    ];
    let batches = proptest::collection::vec(
        proptest::collection::vec(-1_000_000_i64..1_000_000, 0..6),
        0..4,
    );
    (reference_time, result_format, time_zone, batches).prop_map(
        |(reference_time, result_format, time_zone, batches)| Generated {
            members: format!("{reference_time}{result_format}{time_zone}"),
            batches,
        },
    )
}

fn requests() -> impl Strategy<Value = Vec<Generated>> {
    proptest::collection::vec(generated(), 1..5)
}

fn paces() -> impl Strategy<Value = Paces> {
    proptest::array::uniform5(0_u64..40)
}

/// A fresh request path whose test implementations take `paces`.
fn harness(paces: Paces) -> Harness {
    let harness = Harness::new();
    let stages = [
        &harness.limits.pace,
        &harness.models.1,
        &harness.compiler.pace,
        &harness.executor.pace,
        &harness.receipts.pace,
    ];
    for (pace, milliseconds) in stages.into_iter().zip(paces) {
        pace.set(Duration::from_millis(milliseconds));
    }
    harness
}

/// The bytes of one item of a stream.
fn item_bytes(item: &ResultItem) -> Vec<u8> {
    match item {
        ResultItem::Batch(batch) => {
            let mut bytes = Vec::new();
            let mut writer = StreamWriter::try_new(&mut bytes, &batch.schema()).unwrap();
            writer.write(batch).unwrap();
            writer.finish().unwrap();
            drop(writer);
            bytes
        }
        ResultItem::Bytes(bytes) => bytes.clone(),
        ResultItem::Receipt(receipt) => receipt.as_str().as_bytes().to_vec(),
        ResultItem::Error(error) => serde_json::to_vec(error).unwrap(),
        ResultItem::Moved(job) => serde_json::to_vec(job).unwrap(),
    }
}

/// The response to `generated` asked by `asker` on `harness`, in bytes, and its `request_id`.
fn respond(harness: &Harness, asker: &Identity, generated: &Generated) -> (Vec<Vec<u8>>, String) {
    harness
        .executor
        .sequence
        .lock()
        .unwrap()
        .push_back(Behavior::Rows(generated.batches.clone()));
    let received = harness.receive();
    let body = request(&query_body(&generated.members));
    let response = harness.runtime.block_on(async {
        match harness.path.query(&received, asker, &body).await {
            Ok(stream) => drain(stream).await.iter().map(item_bytes).collect(),
            Err(error) => vec![serde_json::to_vec(&error).unwrap()],
        }
    });
    harness.settle();
    (response, received.request_id.to_string())
}

/// Every response, receipt and audit record of `requests` run in turn by `asker` on a fresh
/// request path.
fn run_all(
    paces: Paces,
    asker: &Identity,
    requests: &[Generated],
) -> (Vec<Vec<Vec<u8>>>, Vec<String>) {
    let harness = harness(paces);
    let responses = requests
        .iter()
        .map(|generated| respond(&harness, asker, generated).0)
        .collect();
    let records = harness
        .audit
        .events()
        .iter()
        .map(|event| format!("{event:?}"))
        .collect();
    (responses, records)
}

/// A reader with the same role as [`identity`] and another value of the attribute row policies
/// read (TST-2.4a).
fn other_reader() -> Identity {
    Identity {
        subject: Subject::new("bruno".to_owned()).unwrap(),
        attributes: BTreeMap::from([("region".to_owned(), serde_json::json!("south"))]),
        token_id: Some("token-8".to_owned()),
        ..identity()
    }
}

/// `response` with every occurrence of `request_id` replaced by a mark.
fn without_request_id(response: Vec<Vec<u8>>, request_id: &str) -> Vec<String> {
    response
        .into_iter()
        .map(|bytes| String::from_utf8_lossy(&bytes).replace(request_id, "<request_id>"))
        .collect()
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn eng_4_1_two_fresh_paths_give_byte_identical_responses_receipts_and_records(
        requests in requests(),
        paces in paces(),
    ) {
        let first = run_all(paces, &identity(), &requests);
        let second = run_all(paces, &identity(), &requests);
        prop_assert!(!first.1.is_empty());
        prop_assert_eq!(first, second);
    }

    #[test]
    fn eng_5_6_isolation_a_response_is_the_same_whether_or_not_another_profile_asked_first(
        before in requests(),
        asked in generated(),
        paces in paces(),
    ) {
        let alone = harness(paces);
        let (response, request_id) = respond(&alone, &identity(), &asked);
        let expected = without_request_id(response, &request_id);
        let shared = harness(paces);
        for generated in &before {
            respond(&shared, &other_reader(), generated);
        }
        let (response, request_id) = respond(&shared, &identity(), &asked);
        prop_assert_eq!(without_request_id(response, &request_id), expected);
    }
}
