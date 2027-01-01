//! Stages 7 to 10 of the data request path: execute, deliver, sign, record (REC-8, REC-11,
//! REC-12), with test implementations of the interfaces.

#![cfg(test)]

mod query_support;
mod restricted_log;

use std::sync::atomic::Ordering;

use accipiter_contracts::codes::ExecutionCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::{ErrorClass, ErrorSource};
use accipiter_core::{RequestKind, ResultItem};
use accipiter_ports::{
    AuditEvent, CancelledBy, CompileDiagnostic, CompileFailure, EngineDetail, ExecutionFailure,
    Status,
};
use query_support::{
    Behavior, Harness, batches, end_outcome, error_code, identity, query_body, receipt, request,
};

fn json_body() -> String {
    query_body(r#", "result_format": "json""#)
}

#[test]
fn rec_1_1_every_door_follows_the_same_path_and_gets_the_same_fingerprint() {
    let harness = Harness::new();
    let mut fingerprints = Vec::new();
    for door in [Door::Api, Door::Mcp, Door::Sql] {
        let received = harness.receive_at(door);
        let items = harness.runtime.block_on(async {
            let stream = harness
                .path
                .query(&received, &identity(), &request(&query_body("")))
                .await
                .unwrap();
            query_support::drain(stream).await
        });
        harness.settle();
        assert!(receipt(&items).is_some());
        fingerprints.push(
            harness
                .receipts
                .issued
                .lock()
                .unwrap()
                .last()
                .unwrap()
                .fingerprint
                .clone(),
        );
    }
    assert_eq!(fingerprints, ["fp:3:6", "fp:3:6", "fp:3:6"]);
    assert_eq!(harness.audit.starts(), 3);
}

#[test]
fn rec_1_2_the_door_hands_the_request_and_the_core_does_the_rest() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(receipt(&outcome.unwrap()).is_some());
    assert_eq!(harness.compiler.calls(), 1);
    assert_eq!(harness.executor.executions(), 1);
    assert_eq!(harness.audit.starts(), 1);
    assert_eq!(harness.audit.ends_after_start(), 1);
}

#[test]
fn rec_1_3_the_plan_reaches_the_executor_byte_identical() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let documents = harness.executor.documents.lock().unwrap();
    assert_eq!(documents[0], query_support::PLAN_DOCUMENT);
}

#[test]
fn rec_1_4_a_failed_execution_delivers_no_receipt() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        vec![vec![1]],
        ExecutionFailure::Accipiter(accipiter_contracts::codes::ErrorCode::ExdWorkerLost),
    ));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(receipt(&items), None);
    assert_eq!(error_code(&items).as_deref(), Some("ACC_EXD_WORKER_LOST"));
    assert!(matches!(items.last(), Some(ResultItem::Error(_))));
}

#[test]
fn rec_1_5_the_start_record_exists_before_anything_executes() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    assert!(
        harness
            .executor
            .started_before_execution
            .load(Ordering::SeqCst)
    );
}

#[test]
fn rec_11_2_no_batch_leaves_when_the_audit_log_is_down() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let (received, outcome) = harness.run(&query_body(""));
    let error = outcome.unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_AUD_UNAVAILABLE");
    assert_eq!(error.request_id.as_str(), received.request_id.to_string());
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn rec_11_3_the_end_record_carries_the_outcome() {
    let harness = Harness::new();
    let (received, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let events = harness.audit.events();
    let end = end_outcome(&events).unwrap();
    assert_eq!(end.status, Status::Ok);
    let result = end.result.clone().unwrap();
    assert_eq!(result.rows, 3);
    assert_eq!(result.result_fingerprint, "fp:3:6");
    assert_eq!(result.receipt_id, received.request_id.to_string());
    assert!(!result.cache);
}

#[test]
fn rec_11_4_the_receipt_comes_last_with_the_fingerprint_of_what_passed() {
    let harness = Harness::new();
    harness
        .executor
        .set(Behavior::Rows(vec![vec![5], vec![7, 9]]));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(batches(&items).len(), 2);
    assert!(matches!(items.last(), Some(ResultItem::Receipt(_))));
    assert!(receipt(&items).unwrap().ends_with("fp:3:21"));
}

#[test]
fn rec_11_5_no_receipt_when_the_signing_key_is_unreachable() {
    let harness = Harness::new();
    harness
        .receipts
        .key_unavailable
        .store(true, Ordering::SeqCst);
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(receipt(&items), None);
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_RCP_SIGNING_UNAVAILABLE")
    );
    let events = harness.audit.events();
    assert_eq!(
        end_outcome(&events).unwrap().status,
        Status::Error {
            code: "ACC_RCP_SIGNING_UNAVAILABLE".into()
        }
    );
}

#[test]
fn rec_11_5_no_receipt_when_the_end_record_fails() {
    let harness = Harness::new();
    harness
        .audit
        .unavailable_at_end
        .store(true, Ordering::SeqCst);
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(receipt(&items), None);
    assert_eq!(error_code(&items).as_deref(), Some("ACC_AUD_UNAVAILABLE"));
}

#[test]
fn rec_11_6_a_failure_in_the_middle_ends_with_an_error_and_no_receipt() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        vec![vec![1, 2], vec![3]],
        ExecutionFailure::Accipiter(accipiter_contracts::codes::ErrorCode::ExdSourceUnavailable),
    ));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(batches(&items).len(), 2);
    assert_eq!(receipt(&items), None);
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_EXD_SOURCE_UNAVAILABLE")
    );
}

#[test]
fn rec_11_7_the_fingerprint_does_not_depend_on_the_order() {
    let first = Harness::new();
    first
        .executor
        .set(Behavior::Rows(vec![vec![1, 2], vec![3]]));
    let (_, one) = first.run(&query_body(""));
    let second = Harness::new();
    second
        .executor
        .set(Behavior::Rows(vec![vec![3], vec![2, 1]]));
    let (_, other) = second.run(&query_body(""));
    let fingerprint = |harness: &Harness| {
        harness.receipts.issued.lock().unwrap()[0]
            .fingerprint
            .clone()
    };
    assert!(one.is_ok() && other.is_ok());
    assert_eq!(fingerprint(&first), fingerprint(&second));
}

#[test]
fn rcp_1_1_a_delivered_result_carries_a_signed_receipt() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(receipt(&outcome.unwrap()).is_some());
    let issued = harness.receipts.issued.lock().unwrap()[0].clone();
    assert_eq!(issued.rows, 3);
    assert_eq!(issued.start_record.seq.get(), 1);
    assert_eq!(issued.engine_version, "1.0.0");
}

#[test]
fn rcp_1_2_an_error_carries_no_receipt_and_its_request_id() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded),
    ));
    let (received, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(receipt(&items), None);
    let Some(ResultItem::Error(error)) = items.last() else {
        panic!("an error ends the result");
    };
    assert_eq!(error.request_id.as_str(), received.request_id.to_string());
}

#[test]
fn rec_3_2_every_record_and_error_carries_the_request_id() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        vec![vec![1]],
        ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded),
    ));
    let (received, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    let Some(ResultItem::Error(error)) = items.last() else {
        panic!("an error ends the result");
    };
    assert_eq!(error.request_id.as_str(), received.request_id.to_string());
    for event in harness.audit.events() {
        let id = match event {
            AuditEvent::RequestStart(start) => start.context.request_id,
            AuditEvent::RequestEnd(end) => end.context.request_id,
            other => panic!("unexpected record {other:?}"),
        };
        assert_eq!(id, received.request_id);
    }
}

#[test]
fn rec_8_2_the_effective_limits_are_the_lower_of_plan_and_lane() {
    let harness = Harness::new();
    *harness.compiler.plan_limits.lock().unwrap() = accipiter_ports::PlanLimits {
        timeout: Some(std::time::Duration::from_secs(2)),
        max_rows: Some(40),
    };
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let limits = harness.executor.limits.lock().unwrap()[0];
    assert_eq!(limits.timeout(), std::time::Duration::from_secs(2));
    assert_eq!(limits.max_rows(), 40);
}

#[test]
fn rec_8_3_over_the_rows_or_the_time_the_request_fails_with_rexe() {
    for (code, class, text) in [
        (
            ExecutionCode::ResultRowsExceeded,
            ErrorClass::ResultLimit,
            "REXE-01",
        ),
        (
            ExecutionCode::TimeLimitExceeded,
            ErrorClass::Timeout,
            "REXE-02",
        ),
    ] {
        let harness = Harness::new();
        harness.executor.set(Behavior::Fail(
            Vec::new(),
            ExecutionFailure::Execution(code),
        ));
        let (_, outcome) = harness.run(&query_body(""));
        let items = outcome.unwrap();
        let Some(ResultItem::Error(error)) = items.last() else {
            panic!("an error ends the result");
        };
        assert_eq!(error.code.as_str(), text);
        assert_eq!(error.class, class);
        assert_eq!(error.source, ErrorSource::Menura);
        assert_eq!(receipt(&items), None);
    }
}

#[test]
fn rec_8_5_a_column_of_another_type_fails_and_delivers_nothing() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::ResultSchemaMismatch,
    ));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(batches(&items).len(), 0);
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_REC_RESULT_SCHEMA_MISMATCH")
    );
}

#[test]
fn rec_8_5_a_plan_column_that_cannot_be_checked_is_refused_before_execution() {
    let harness = Harness::new();
    *harness.compiler.column_type.lock().unwrap() =
        Some(serde_json::json!({"kind": "unsupported"}));
    let (_, outcome) = harness.run(&query_body(""));
    assert_eq!(
        outcome.unwrap_err().code.as_str(),
        "ACC_REC_RESULT_SCHEMA_MISMATCH"
    );
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn rec_8_7_a_menura_runtime_code_is_delivered_as_menura_s() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::Runtime("RDER-01".to_owned()),
    ));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    let Some(ResultItem::Error(error)) = items.last() else {
        panic!("an error ends the result");
    };
    assert_eq!(error.code.as_str(), "RDER-01");
    assert_eq!(error.source, ErrorSource::Menura);
    assert_eq!(error.class, ErrorClass::InvalidQuery);
    assert_eq!(
        error.message.as_str(),
        "The query failed while it ran in the data store."
    );
}

#[test]
fn rec_2_8_json_over_ten_thousand_rows_fails_and_is_not_truncated() {
    let harness = Harness::new();
    let rows: Vec<i64> = (0..10_001).collect();
    harness.executor.set(Behavior::Rows(vec![rows]));
    let (_, outcome) = harness.run(&json_body());
    let items = outcome.unwrap();
    assert_eq!(batches(&items).len(), 0);
    assert_eq!(receipt(&items), None);
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_REC_RESULT_FORMAT_TOO_LARGE")
    );
    let harness = Harness::new();
    harness
        .executor
        .set(Behavior::Rows(vec![(0..10_000).collect()]));
    let (_, outcome) = harness.run(&json_body());
    assert!(receipt(&outcome.unwrap()).is_some());
}

#[test]
fn rec_2_9_arrow_and_json_give_the_same_fingerprint() {
    let arrow = Harness::new();
    let (_, one) = arrow.run(&query_body(""));
    let json = Harness::new();
    let (_, other) = json.run(&json_body());
    assert!(one.is_ok() && other.is_ok());
    let fingerprint = |harness: &Harness| {
        harness.receipts.issued.lock().unwrap()[0]
            .fingerprint
            .clone()
    };
    assert_eq!(fingerprint(&arrow), fingerprint(&json));
}

#[test]
fn rec_12_1_dropping_the_stream_cancels_the_execution() {
    let harness = Harness::new();
    harness.executor.set(Behavior::UntilCancelled);
    let received = harness.receive();
    harness.runtime.block_on(async {
        let mut stream = harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        assert!(matches!(stream.next().await, Some(ResultItem::Batch(_))));
        drop(stream);
    });
    harness.settle();
    assert!(harness.executor.cancelled.load(Ordering::SeqCst));
}

#[test]
fn adm_10_3_the_deliveries_end_once_a_cancelled_request_recorded_its_end() {
    let harness = Harness::new();
    harness.executor.set(Behavior::UntilCancelled);
    let received = harness.receive();
    harness.runtime.block_on(async {
        harness.path.deliveries_ended().await;
        let mut stream = harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        assert!(matches!(stream.next().await, Some(ResultItem::Batch(_))));
        let waited = std::time::Duration::from_millis(50);
        let ended = tokio::time::timeout(waited, harness.path.deliveries_ended()).await;
        assert!(ended.is_err(), "a delivery is in progress");
        drop(stream);
        harness.path.deliveries_ended().await;
        let events = harness.audit.events.lock().unwrap();
        let last = format!("{:?}", events.last().unwrap());
        assert!(last.contains("Cancelled"), "{last}");
    });
}

#[test]
fn rec_12_2_a_cancelled_request_is_recorded_with_who_cancelled_it() {
    let harness = Harness::new();
    harness.executor.set(Behavior::UntilCancelled);
    let received = harness.receive();
    harness.runtime.block_on(async {
        let stream = harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        drop(stream);
    });
    harness.settle();
    let events = harness.audit.events();
    assert_eq!(
        end_outcome(&events).unwrap().status,
        Status::Cancelled {
            code: "ACC_REC_CANCELLED".into(),
            by: CancelledBy::Client
        }
    );
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

// Covers: behavior/limits/basic.md#15
#[test]
fn lim_4_3_a_complete_answer_is_counted_until_its_place_is_given_back() {
    let harness = Harness::new();
    let released = || harness.limits.released.load(Ordering::SeqCst);
    let place = harness.path.enter(RequestKind::Other).unwrap();
    let received = harness.receive().answered_in(&place);
    harness.runtime.block_on(async {
        let request = request(&query_body(""));
        let identity = identity();
        let started = harness.path.query(&received, &identity, &request);
        let mut stream = started.await.unwrap();
        while stream.next().await.is_some() {}
        harness.path.deliveries_ended().await;
    });
    assert_eq!(released(), 0, "its last byte was not written");
    drop(place);
    assert_eq!(released(), 1);
}

#[test]
fn rec_12_3_a_cancelled_result_gets_no_receipt() {
    let harness = Harness::new();
    harness.executor.set(Behavior::UntilCancelled);
    let received = harness.receive();
    harness.runtime.block_on(async {
        let stream = harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        drop(stream);
    });
    harness.settle();
    assert!(harness.receipts.issued.lock().unwrap().is_empty());
}

#[test]
fn err_1_6_the_message_of_the_data_store_goes_only_to_the_technical_log() {
    let harness = Harness::new();
    let detail = "Conversion Error: table secret_orders value 'north-7'";
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::Engine {
            code: accipiter_contracts::codes::ErrorCode::ExdEngineError,
            detail: EngineDetail::new(detail.to_owned()),
        },
    ));
    let (log, (received, outcome)) = restricted_log::capture(|| harness.run(&query_body("")));
    let items = outcome.unwrap();
    assert_eq!(error_code(&items).as_deref(), Some("ACC_EXD_ENGINE_ERROR"));
    assert!(
        items
            .iter()
            .all(|item| !format!("{item:?}").contains("secret_orders"))
    );
    assert!(!format!("{:?}", harness.audit.events()).contains("secret_orders"));
    assert_eq!(
        log,
        [(
            received.request_id.to_string(),
            "ACC_EXD_ENGINE_ERROR".to_owned(),
            detail.to_owned()
        )]
    );
}

#[test]
fn lim_6_2_result_bytes_over_the_lane_cancel_the_execution() {
    let harness = Harness::new();
    *harness.limits.max_result_bytes.lock().unwrap() = Some(8);
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(error_code(&items).as_deref(), Some("ACC_LIM_RESULT_BYTES"));
    assert_eq!(receipt(&items), None);
}

#[test]
fn err_1_9_an_unexpected_failure_is_internal_with_its_request_and_the_next_request_runs() {
    let harness = Harness::new();
    harness
        .executor
        .sequence
        .lock()
        .unwrap()
        .push_back(Behavior::Panic);
    let (received, outcome) = harness.run(&json_body());
    let items = outcome.unwrap();
    let error = items
        .iter()
        .find_map(|item| match item {
            ResultItem::Error(error) => Some(error.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(error.code.as_str(), "ACC_INTERNAL");
    assert_eq!(error.class, ErrorClass::Internal);
    assert_eq!(error.request_id.as_str(), received.request_id.to_string());
    assert_eq!(error.message.as_str(), "An unexpected error occurred.");
    assert_eq!(error.diagnostics, None);
    let shown = serde_json::to_string(&error).unwrap();
    assert!(
        !shown.contains("corrupt") && !shown.contains("/var/lib"),
        "{shown}"
    );
    assert!(receipt(&items).is_none());
    let (_, next) = harness.run(&json_body());
    assert!(receipt(&next.unwrap()).is_some(), "the process goes on");
}

#[test]
fn err_1_3_a_menura_answer_without_a_code_is_an_internal_error() {
    let unnamed = CompileDiagnostic {
        code: String::new(),
        message: "Unknown metric".to_owned(),
        location: None,
    };
    for diagnostics in [vec![], vec![unnamed]] {
        let harness = Harness::new();
        *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Rejected {
            diagnostics,
            warnings: Vec::new(),
        });
        let (_, outcome) = harness.run(&query_body(""));
        assert_eq!(outcome.unwrap_err().code.as_str(), "ACC_INTERNAL");
    }
    let harness = Harness::new();
    let failure = ExecutionFailure::Runtime(String::new());
    harness.executor.set(Behavior::Fail(Vec::new(), failure));
    let (_, outcome) = harness.run(&query_body(""));
    let code = error_code(&outcome.unwrap());
    assert_eq!(code.as_deref(), Some("ACC_INTERNAL"));
}
