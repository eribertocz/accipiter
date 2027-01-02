//! The real chain of the request path, wired by hand: the core with `accipiter-limits`, the
//! model registry and the compiler of `accipiter-semantic`, the `DuckDB` worker processes,
//! `accipiter-audit` and `accipiter-receipt` over a local durable place, from the request to the
//! signed receipt and its status (REC-1.1, REC-11, RCP-1.1, API-6.1); what the places hold after
//! it, and what two replicas give (OPS-2.4, OPS-2.5, OPS-3.2); the time of each stage in the end
//! record (AUD-3.1); and the real dependencies that `/readyz` asks (API-9.2). The model, its
//! catalog documents and its data are the Menura conformance model `cat-state-valid-001` at the
//! commit of TEC-3 (TST-3.5), never copied here; without them, or without the worker binary, the
//! test prints one skip line, or fails when `CI` is set.

#![cfg(test)]
mod common;
mod discover_support;
mod request_path_support;
mod unwatched_support;

use std::fs;
use std::time::Duration;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::{QueryPath, ResultItem};
use accipiter_ports::{ReadinessProbe, SystemClock};
use accipiter_storage::StoreReadiness;

use request_path_support::patient_audit::patient_audit;
use request_path_support::*;

#[test]
fn rec_1_1_a_request_runs_the_real_chain_to_a_signed_receipt() {
    let (Some(model), Some(program)) = (conformance_model(), worker_program()) else {
        return;
    };
    let root = std::env::temp_dir().join(format!("accipiter-request-path-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let path = query_path(&model, program, &root);
    let body = br#"{"contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {"metrics": [{"metric": "total_amount", "alias": "total_amount"}]},
        "reference_time": "2026-11-15T12:00:00-04:00"}"#;
    let request = check_request(body, RequestSizeLimit::DEFAULT).unwrap();
    let received = path.receive(Door::Api, Purpose::Query).unwrap();
    let items = block_on(async {
        let mut stream = path.query(&received, &analyst(), &request).await.unwrap();
        let mut items = Vec::new();
        while let Some(item) = stream.next().await {
            items.push(item);
        }
        items
    });
    assert_eq!(total(&items), 22, "{items:?}");
    let Some(ResultItem::Receipt(receipt)) = items.last() else {
        panic!("the result ends with its receipt: {items:?}");
    };
    assert_eq!(receipt.as_str().split('.').count(), 3, "a compact JWS");
    let chains = fs::read_dir(root.join("durable/audit")).unwrap().count();
    assert_eq!(chains, 1, "one chain");
    let reading = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
    let requested = received.request_id.to_string();
    let status = block_on(path.request_status(reading, &analyst(), &requested)).unwrap();
    assert_eq!(
        status.state.name(),
        "succeeded",
        "API-6.1 over the work place"
    );
}

/// The request of the total amount by order status: the rows `OPEN` 15 and `CLOSED` 7.
const BY_STATUS: &[u8] = br#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"dimensions": ["orders.status"],
              "metrics": [{"metric": "total_amount", "alias": "total_amount"}]},
    "reference_time": "2026-11-15T12:00:00-04:00"}"#;

/// Runs `body` on `path` and collects every item of its result.
fn run(path: &QueryPath, body: &[u8]) -> Vec<ResultItem> {
    let request = check_request(body, RequestSizeLimit::DEFAULT).unwrap();
    let received = path.receive(Door::Api, Purpose::Query).unwrap();
    block_on(async {
        let mut stream = path.query(&received, &analyst(), &request).await.unwrap();
        let mut items = Vec::new();
        while let Some(item) = stream.next().await {
            items.push(item);
        }
        items
    })
}

#[test]
fn ops_2_4_no_object_of_any_place_holds_a_result_value_or_the_sealed_request() {
    let (Some(model), Some(program)) = (conformance_model(), worker_program()) else {
        return;
    };
    let root = fresh_root("no-values");
    let path = query_path(&model, program, &root);
    for _ in 0..3 {
        let items = run(&path, BY_STATUS);
        assert!(
            matches!(items.last(), Some(ResultItem::Receipt(_))),
            "{items:?}"
        );
        let shown = |item: &ResultItem| match item {
            ResultItem::Batch(batch) => format!("{batch:?}").contains("CLOSED"),
            _ => false,
        };
        assert!(items.iter().any(shown), "the value is in the result");
    }
    let business: [&[u8]; 2] = [b"CLOSED", br#""alias":"total_amount""#];
    let places = ["durable", "seals", "work"].map(|place| stored_files(&root.join(place)));
    for (file, content) in places.into_iter().flatten() {
        for value in business {
            let found = content.windows(value.len()).any(|window| window == value);
            assert!(!found, "{} holds a result or the request", file.display());
        }
    }
}

#[test]
fn ops_2_5_and_api_6_4_the_work_place_holds_only_the_status_of_the_request() {
    let (Some(model), Some(program)) = (conformance_model(), worker_program()) else {
        return;
    };
    let root = fresh_root("work-place");
    let path = query_path(&model, program, &root);
    let items = run(&path, BY_STATUS);
    assert!(
        matches!(items.last(), Some(ResultItem::Receipt(_))),
        "{items:?}"
    );
    let (work, durable) = (root.join("work"), root.join("durable"));
    let written = stored_files(&work);
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(written[0].0.starts_with(work.join("requests")));
    let kept = stored_files(&durable);
    assert!(
        kept.iter()
            .all(|(file, _)| !file.starts_with(durable.join("requests")))
    );
}

#[test]
fn ops_3_2_two_identical_requests_on_two_replicas_both_run_with_equal_fingerprints() {
    let (Some(model), Some(program)) = (conformance_model(), worker_program()) else {
        return;
    };
    let first_root = fresh_root("replica-1");
    let second_root = fresh_root("replica-2");
    let first = query_path(&model, program.clone(), &first_root);
    let second = query_path(&model, program, &second_root);
    for path in [&first, &second] {
        let items = run(path, BY_STATUS);
        assert!(
            matches!(items.last(), Some(ResultItem::Receipt(_))),
            "{items:?}"
        );
    }
    let fingerprints: Vec<serde_json::Value> = [&first_root, &second_root]
        .iter()
        .map(|root| {
            let ends = end_records(root);
            assert_eq!(ends.len(), 1, "each replica ran the request itself");
            assert_eq!(ends[0]["outcome"]["cache"], false);
            ends[0]["outcome"]["result_fingerprint"].clone()
        })
        .collect();
    assert!(fingerprints[0].as_str().unwrap().starts_with("acc-fp2:"));
    assert_eq!(fingerprints[0], fingerprints[1]);
}

#[test]
fn aud_3_1_the_end_record_of_the_real_chain_carries_the_time_of_its_stages() {
    let (Some(model), Some(program)) = (conformance_model(), worker_program()) else {
        return;
    };
    let root = fresh_root("timings");
    let path = query_path(&model, program, &root);
    let items = run(&path, BY_STATUS);
    assert!(
        matches!(items.last(), Some(ResultItem::Receipt(_))),
        "{items:?}"
    );
    let ends = end_records(&root);
    let timings = ends[0]["timings_ms"].as_object().unwrap();
    let stages: Vec<&str> = timings.keys().map(String::as_str).collect();
    assert_eq!(stages, ["compile", "execute", "limit", "pin", "receipt"]);
    assert!(timings.values().all(serde_json::Value::is_u64));
}

#[test]
fn api_9_2_the_real_dependencies_answer_the_background_check() {
    let Some(program) = worker_program() else {
        return;
    };
    let root = fresh_root("readiness");
    let places = places(&root);
    let audit = patient_audit(places.durable(), SystemClock::new(), common::sealing());
    let pool = worker_pool(program, &root);
    let durable = StoreReadiness::new(places.durable());
    assert!(
        block_on(audit.is_available()),
        "the start-up record is written"
    );
    assert!(block_on(durable.is_available()));
    assert!(block_on(pool.is_available()));
    for process in pool.process_ids() {
        kill(process);
    }
    let lost = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        !block_on(pool.is_available())
    });
    assert!(lost, "no worker process is ready once every one is lost");
}

/// Terminates the process `id`, as the system would lose it.
fn kill(id: u32) {
    #[cfg(unix)]
    let status = std::process::Command::new("kill")
        .args(["-9", &id.to_string()])
        .status();
    #[cfg(windows)]
    let status = std::process::Command::new("taskkill")
        .args(["/F", "/PID", &id.to_string()])
        .status();
    assert!(status.unwrap().success());
}
