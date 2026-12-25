//! Stage 4 with a session ticket and without one, the gone state, the single retry and what the
//! audit log and the receipt state of the pin (REC-5, REC-11.2, SES-2.4 to SES-2.7, SES-7,
//! SES-8.1, RCP-2.1, RCP-2.3).

#![cfg(test)]

mod query_support;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::ResultItem;
use accipiter_ports::{AuditEvent, ExecutionFailure, ReceiptFacts, Status};
use query_support::{
    Behavior, Harness, MANIFEST, NEWER_MANIFEST, PINNED_MANIFEST, PINNED_REFERENCE_TIME,
    PINNED_TIME_ZONE, PinCall, SESSION_ID, batches, error_code, publication_of, query_body,
    receipt, table,
};

/// The ticket the requests of these tests present.
const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";

fn with_ticket(extra: &str) -> String {
    query_body(&format!(r#", "session": "{TICKET}"{extra}"#))
}

fn starts(harness: &Harness) -> Vec<accipiter_ports::RequestStart> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::RequestStart(start) => Some(*start),
            _ => None,
        })
        .collect()
}

fn end_codes(harness: &Harness) -> Vec<String> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::RequestEnd(end) => Some(match end.status {
                Status::Error { code } | Status::Cancelled { code, .. } => code.into_owned(),
                Status::Ok => "ok".to_owned(),
            }),
            _ => None,
        })
        .collect()
}

/// The kinds of the records of the audit log, each of the request `request_id`.
fn records_of(harness: &Harness, request_id: accipiter_contracts::RequestId) -> Vec<&'static str> {
    harness
        .audit
        .events()
        .iter()
        .map(|event| match event {
            AuditEvent::RequestStart(start) => {
                assert_eq!(start.context.request_id, request_id);
                "start"
            }
            AuditEvent::RequestEnd(end) => {
                assert_eq!(end.context.request_id, request_id);
                "end"
            }
            _ => "other",
        })
        .collect()
}

fn issued(harness: &Harness) -> Vec<ReceiptFacts> {
    harness.receipts.issued.lock().unwrap().clone()
}

fn failed_with(harness: &Harness, body: &str) -> String {
    let (_, outcome) = harness.run(body);
    outcome.unwrap_err().code.as_str().to_owned()
}

#[test]
fn rec_5_1_a_ticket_pins_its_model_publication_reference_time_and_time_zone() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&with_ticket(""));
    let items = outcome.unwrap();
    assert!(receipt(&items).is_some());
    let seen = harness.compiler.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.model, "b".repeat(64));
    assert_eq!(seen.manifest, PINNED_MANIFEST);
    assert_eq!(seen.reference_time, PINNED_REFERENCE_TIME);
    assert_eq!(seen.time_zone, PINNED_TIME_ZONE);
    assert_eq!(
        *harness.executor.manifests.lock().unwrap(),
        [PINNED_MANIFEST]
    );
    assert_eq!(
        *harness.sessions.pins.lock().unwrap(),
        [PinCall {
            ticket: TICKET.to_owned(),
            reference_time: None,
            time_zone: None,
        }]
    );
}

#[test]
fn rec_5_1_a_ticket_never_uses_a_more_recent_state() {
    let harness = Harness::new();
    harness
        .publication
        .adopt(publication_of(NEWER_MANIFEST, Vec::new()));
    harness.run(&with_ticket("")).1.unwrap();
    assert_eq!(
        *harness.executor.manifests.lock().unwrap(),
        [PINNED_MANIFEST]
    );
    assert_eq!(issued(&harness)[0].manifest_id.as_str(), PINNED_MANIFEST);
}

#[test]
fn rec_5_1_the_reference_time_and_time_zone_of_the_request_are_checked_against_the_ticket() {
    let harness = Harness::new();
    harness
        .sessions
        .refuse_pin(ErrorCode::RecSessionConflict, "ACC_REC_SESSION_CONFLICT");
    let body = with_ticket(r#", "reference_time": "2026-12-02T08:00:00Z", "time_zone": "UTC""#);
    assert_eq!(failed_with(&harness, &body), "ACC_REC_SESSION_CONFLICT");
    assert_eq!(
        harness.sessions.pins.lock().unwrap()[0],
        PinCall {
            ticket: TICKET.to_owned(),
            reference_time: Some("2026-12-02T08:00:00Z".to_owned()),
            time_zone: Some("UTC".to_owned()),
        }
    );
    assert_eq!(harness.compiler.calls(), 0);
    assert_eq!(starts(&harness).len(), 0);
    assert_eq!(end_codes(&harness), ["ACC_REC_SESSION_CONFLICT"]);
}

#[test]
fn rec_5_2_without_a_ticket_the_active_model_and_the_current_publication_are_pinned() {
    let harness = Harness::new();
    harness.run(&query_body("")).1.unwrap();
    let seen = harness.compiler.seen.lock().unwrap()[0].clone();
    assert_eq!(seen.model, "a".repeat(64));
    assert_eq!(seen.manifest, MANIFEST);
    assert_eq!(harness.sessions.pins.lock().unwrap().len(), 0);
}

#[test]
fn ses_2_6_an_invalid_ticket_answers_invalid_and_records_only_its_cause() {
    for cause in [
        "ACC_SES_TICKET_OWNER",
        "ACC_SES_TICKET_CLOSED",
        "ACC_SES_TICKET_SIGNATURE",
    ] {
        let harness = Harness::new();
        harness
            .sessions
            .refuse_pin(ErrorCode::SesTicketInvalid, cause);
        assert_eq!(
            failed_with(&harness, &with_ticket("")),
            "ACC_SES_TICKET_INVALID"
        );
        assert_eq!(end_codes(&harness), [cause]);
        assert_eq!(harness.compiler.calls(), 0);
        assert_eq!(starts(&harness).len(), 0);
    }
}

#[test]
fn ses_2_8_a_valid_ticket_refused_at_stage_4_gives_its_session_to_the_end_record() {
    let harness = Harness::new();
    harness
        .sessions
        .refuse_valid_pin(ErrorCode::SesPinnedStateGone);
    assert_eq!(
        failed_with(&harness, &with_ticket("")),
        "ACC_SES_PINNED_STATE_GONE"
    );
    let end = query_support::end_outcome(&harness.audit.events())
        .cloned()
        .unwrap();
    assert_eq!(
        end.context
            .session_id
            .as_ref()
            .map(accipiter_contracts::Uuid::as_str),
        Some(SESSION_ID)
    );
    harness
        .sessions
        .refuse_pin(ErrorCode::SesTicketInvalid, "ACC_SES_TICKET_OWNER");
    let harness_events_before = harness.audit.events().len();
    failed_with(&harness, &with_ticket(""));
    let events = harness.audit.events();
    let end = query_support::end_outcome(&events[harness_events_before..]).unwrap();
    assert_eq!(end.context.session_id, None);
}

#[test]
fn ses_7_1_an_expired_ticket_answers_expired() {
    let harness = Harness::new();
    harness
        .sessions
        .refuse_pin(ErrorCode::SesExpired, "ACC_SES_EXPIRED");
    assert_eq!(failed_with(&harness, &with_ticket("")), "ACC_SES_EXPIRED");
    assert_eq!(end_codes(&harness), ["ACC_SES_EXPIRED"]);
}

#[test]
fn ses_7_3_a_stale_list_of_closed_sessions_answers_unavailable() {
    let harness = Harness::new();
    harness
        .sessions
        .refuse_pin(ErrorCode::SesUnavailable, "ACC_SES_UNAVAILABLE");
    assert_eq!(
        failed_with(&harness, &with_ticket("")),
        "ACC_SES_UNAVAILABLE"
    );
}

#[test]
fn ses_7_4_what_the_ticket_pinned_gone_at_stage_4_is_not_replaced() {
    let harness = Harness::new();
    harness
        .sessions
        .refuse_pin(ErrorCode::SesPinnedStateGone, "ACC_SES_PINNED_STATE_GONE");
    assert_eq!(
        failed_with(&harness, &with_ticket("")),
        "ACC_SES_PINNED_STATE_GONE"
    );
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn ses_7_4_a_version_expired_at_stage_7_with_a_ticket_is_gone_and_never_retried() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
    ));
    harness
        .publication
        .adopt(publication_of(NEWER_MANIFEST, Vec::new()));
    let (_, outcome) = harness.run(&with_ticket(""));
    let items = outcome.unwrap();
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_SES_PINNED_STATE_GONE")
    );
    assert_eq!(harness.executor.executions(), 1);
    assert_eq!(starts(&harness).len(), 1);
    assert_eq!(end_codes(&harness), ["ACC_SES_PINNED_STATE_GONE"]);
}

#[test]
fn ses_7_5_a_request_without_a_ticket_is_retried_once_with_the_most_recent_state() {
    let harness = Harness::new();
    harness
        .executor
        .sequence
        .lock()
        .unwrap()
        .push_back(Behavior::Fail(
            Vec::new(),
            ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
        ));
    harness.publication.adopt_after_next_read(publication_of(
        NEWER_MANIFEST,
        vec![table("sales.orders", Some("t-9"))],
    ));
    let (received, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(batches(&items).len(), 2);
    assert!(receipt(&items).is_some());
    assert!(
        !items
            .iter()
            .any(|item| matches!(item, ResultItem::Error(_)))
    );
    assert_eq!(
        *harness.executor.manifests.lock().unwrap(),
        [MANIFEST, NEWER_MANIFEST]
    );
    assert_eq!(
        records_of(&harness, received.request_id),
        ["start", "end", "start", "end"]
    );
    assert_eq!(end_codes(&harness), ["ACC_EXD_VERSION_EXPIRED", "ok"]);
    let pinned: Vec<String> = starts(&harness)
        .iter()
        .map(|start| start.pinned.as_ref().unwrap().manifest_id.clone())
        .collect();
    assert_eq!(pinned, [MANIFEST, NEWER_MANIFEST]);
    let facts = issued(&harness);
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].manifest_id.as_str(), NEWER_MANIFEST);
    assert_eq!(facts[0].tables_read[0].version(), Some("t-9"));
}

#[test]
fn ses_7_5_without_another_publication_there_is_no_retry() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
    ));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_EXD_VERSION_EXPIRED")
    );
    assert_eq!(harness.executor.executions(), 1);
    assert_eq!(end_codes(&harness), ["ACC_EXD_VERSION_EXPIRED"]);
}

#[test]
fn ses_7_5_once_data_has_left_there_is_no_retry() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        vec![vec![1]],
        ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
    ));
    harness
        .publication
        .adopt_after_next_read(publication_of(NEWER_MANIFEST, Vec::new()));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(batches(&items).len(), 1);
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_EXD_VERSION_EXPIRED")
    );
    assert_eq!(harness.executor.executions(), 1);
}

#[test]
fn ses_7_5_a_retry_that_fails_answers_its_code_and_is_not_retried_again() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
    ));
    harness
        .publication
        .adopt_after_next_read(publication_of(NEWER_MANIFEST, Vec::new()));
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_EXD_VERSION_EXPIRED")
    );
    assert_eq!(harness.executor.executions(), 2);
    assert_eq!(
        end_codes(&harness),
        ["ACC_EXD_VERSION_EXPIRED", "ACC_EXD_VERSION_EXPIRED"]
    );
}

#[test]
fn ses_7_5_a_retry_refused_before_it_executes_answers_its_own_code() {
    let harness = Harness::new();
    harness
        .executor
        .sequence
        .lock()
        .unwrap()
        .push_back(Behavior::Fail(
            Vec::new(),
            ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
        ));
    harness
        .publication
        .adopt_after_next_read(publication_of(NEWER_MANIFEST, Vec::new()));
    let compilations = [None, Some(accipiter_ports::CompileFailure::Internal)];
    harness
        .compiler
        .sequence
        .lock()
        .unwrap()
        .extend(compilations);
    let (_, outcome) = harness.run(&query_body(""));
    let items = outcome.unwrap();
    harness.until(|| end_codes(&harness).len() == 2);
    assert_eq!(error_code(&items).as_deref(), Some("ACC_INTERNAL"));
    assert_eq!(harness.executor.executions(), 1);
    assert_eq!(starts(&harness).len(), 1);
    assert_eq!(
        end_codes(&harness),
        ["ACC_EXD_VERSION_EXPIRED", "ACC_INTERNAL"]
    );
}

#[test]
fn rec_11_2_the_start_record_holds_the_pin_and_the_session_never_the_ticket() {
    let harness = Harness::new();
    harness.run(&with_ticket("")).1.unwrap();
    let start = starts(&harness).remove(0);
    assert_eq!(
        start
            .context
            .session_id
            .as_ref()
            .map(accipiter_contracts::Uuid::as_str),
        Some(SESSION_ID)
    );
    let pinned = start.pinned.unwrap();
    assert_eq!(pinned.model, "b".repeat(64));
    assert_eq!(pinned.manifest_id, PINNED_MANIFEST);
    assert_eq!(pinned.reference_time, PINNED_REFERENCE_TIME);
    assert_eq!(pinned.time_zone, PINNED_TIME_ZONE);
    let recorded = format!("{:?}", harness.audit.events());
    assert!(!recorded.contains(TICKET));
}

#[test]
fn rec_5_4_the_receipt_states_the_session_and_the_tables_read_of_the_pinned_publication() {
    let harness = Harness::new();
    harness.run(&with_ticket("")).1.unwrap();
    let facts = issued(&harness).remove(0);
    assert_eq!(
        facts
            .session_id
            .as_ref()
            .map(accipiter_contracts::Uuid::as_str),
        Some(SESSION_ID)
    );
    assert!(facts.past_session);
    assert_eq!(facts.model.as_str(), "b".repeat(64));
    assert_eq!(facts.reference_time, PINNED_REFERENCE_TIME);
    assert_eq!(facts.time_zone, PINNED_TIME_ZONE);
    let read: Vec<(&str, Option<&str>)> = facts
        .tables_read
        .iter()
        .map(|table| (table.name.as_str(), table.version()))
        .collect();
    assert_eq!(read, [("sales.orders", Some("t-5"))]);
    assert_eq!(facts.published_at.as_str(), "2027-01-15T06:00:00Z");
}

#[test]
fn ses_8_1_a_request_without_a_ticket_states_no_session_and_its_live_table() {
    let harness = Harness::new();
    harness.run(&query_body("")).1.unwrap();
    let facts = issued(&harness).remove(0);
    assert_eq!(facts.session_id, None);
    assert!(!facts.past_session);
    assert_eq!(facts.tables_read.len(), 1);
    assert!(facts.tables_read[0].is_live_table());
}

#[test]
fn rcp_2_8_the_retention_ends_retention_days_after_the_day_of_the_start_record() {
    let harness = Harness::new();
    harness.run(&query_body("")).1.unwrap();
    let facts = issued(&harness).remove(0);
    // The start record holds 2027-01-15T08:00:00Z: its period starts at 2027-01-15T00:00:00Z.
    let day = 86_400 * 1_000_000_000_i128;
    let period_start = query_support::RECEIVED_AT - 8 * 3_600 * 1_000_000_000;
    assert_eq!(
        facts.retention_ends_at.unix_nanoseconds(),
        period_start + 1825 * day
    );
    assert_eq!(
        facts.readable_until.unix_nanoseconds(),
        query_support::READABLE_UNTIL
    );
}

#[test]
fn ses_7_5_the_retry_hands_the_door_the_columns_of_its_own_plan() {
    let harness = Harness::new();
    let first = serde_json::json!({"kind": "integer", "bits": 32, "signed": true});
    let retried = serde_json::json!({"kind": "integer", "bits": 64, "signed": true});
    harness
        .compiler
        .column_types
        .lock()
        .unwrap()
        .extend([first.clone(), retried.clone()]);
    harness
        .executor
        .sequence
        .lock()
        .unwrap()
        .push_back(Behavior::Fail(
            Vec::new(),
            ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
        ));
    harness
        .publication
        .adopt_after_next_read(publication_of(NEWER_MANIFEST, Vec::new()));
    let received = harness.receive();
    let (announced, columns, items) = harness.runtime.block_on(async {
        let request = query_support::request(&query_body(""));
        let mut stream = harness
            .path
            .query(&received, &query_support::identity(), &request)
            .await
            .unwrap();
        let announced = stream.columns()[0].logical_type.clone();
        let mut items = Vec::new();
        while let Some(item) = stream.next().await {
            items.push(item);
        }
        (announced, stream.columns(), items)
    });
    harness.settle();
    assert_eq!(
        announced, first,
        "before any data, the columns of the first plan"
    );
    assert!(receipt(&items).is_some());
    assert_eq!(columns[0].logical_type, retried);
}
