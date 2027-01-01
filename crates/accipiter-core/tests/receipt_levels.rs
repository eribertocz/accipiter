//! The auditor and operator levels of a receipt through the core: regenerated from the sealed
//! request with the model and the publication it pinned, checked against the recorded
//! `plan_hash` and compiler, and recorded before they are delivered (RCP-5.2, RCP-5.2a, RCP-6.4a,
//! RCP-6.5a, RCP-6.6).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::RequestForm;
use accipiter_core::{AuditCaller, Identity};
use accipiter_ports::{AuditEvent, CompileFailure, ReadAction, Scope, UserType};
use query_support::{
    Harness, Kept, PINNED_MANIFEST, PINNED_REFERENCE_TIME, PINNED_TIME_ZONE, TestCompiler,
    identity, pinned_model,
};
use serde_json::{Map, Value, json};

const FIRST: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000001";

/// An auditor and operator of another identity than the one that made the requests.
fn auditor() -> Identity {
    Identity {
        subject: accipiter_ports::Subject::new("auditor-1".to_owned()).unwrap(),
        scopes: BTreeSet::from([Scope::Audit, Scope::Operate]),
        ..identity()
    }
}

type Level = Result<Map<String, Value>, Box<ErrorDocument>>;

fn full(harness: &Harness, requested: &str) -> Level {
    let caller = auditor();
    let request_id = harness.path.first_stages().start().unwrap();
    let caller = AuditCaller {
        request_id,
        door: Door::Api,
        identity: &caller,
    };
    harness
        .runtime
        .block_on(harness.path.full_receipt(caller, requested))
}

fn technical(harness: &Harness, requested: &str) -> Level {
    let caller = auditor();
    let request_id = harness.path.first_stages().start().unwrap();
    let caller = AuditCaller {
        request_id,
        door: Door::Api,
        identity: &caller,
    };
    harness
        .runtime
        .block_on(harness.path.technical_receipt(caller, requested))
}

fn code(level: Level) -> String {
    level.unwrap_err().code.as_str().to_owned()
}

/// The `audit_read` records written, with their action and filter.
fn reads(harness: &Harness) -> Vec<(ReadAction, Map<String, Value>)> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::AuditRead(read) => Some((read.action, read.filter)),
            _ => None,
        })
        .collect()
}

/// A harness that keeps the request [`FIRST`], made with an actor.
fn kept() -> Harness {
    let harness = Harness::new();
    let mut kept = Kept::new(FIRST, 7);
    kept.identity.actor = Some("agent-9".to_owned());
    harness.keep(&kept);
    harness
}

#[test]
fn rcp_6_4a_the_full_receipt_has_exactly_its_members() {
    let harness = kept();
    let answer = full(&harness, FIRST).unwrap();
    let members: Vec<&str> = answer.keys().map(String::as_str).collect();
    assert_eq!(
        members,
        [
            "explanation",
            "identity",
            "lineage",
            "receipt",
            "regeneration_notice",
            "roles",
            "scopes",
            "tables",
            "warnings",
        ]
    );
    assert_eq!(answer["receipt"]["receipt_id"], FIRST);
    assert_eq!(answer["regeneration_notice"], Value::Null);
    assert_eq!(
        answer["identity"],
        json!({"issuer_id": "company", "subject": "alice", "actor": "agent-9"})
    );
    assert_eq!(answer["roles"], json!(["analyst"]));
    assert_eq!(answer["scopes"], json!(["accipiter:query"]));
    let plan = TestCompiler::plan_detail();
    assert_eq!(answer["lineage"], plan.lineage);
    assert_eq!(answer["explanation"], plan.explanation);
    assert_eq!(answer["warnings"], plan.warnings);
}

#[test]
fn rcp_6_4a_tables_are_the_tables_read_with_their_versions() {
    let harness = kept();
    let answer = full(&harness, FIRST).unwrap();
    assert_eq!(
        answer["tables"],
        json!([{"table": "sales.orders", "version": "t-5"}])
    );
}

#[test]
fn rcp_5_2a_the_request_is_compiled_again_as_it_was_pinned() {
    let harness = kept();
    full(&harness, FIRST).unwrap();
    let seen = harness.compiler.seen.lock().unwrap().clone();
    let [seen] = seen.as_slice() else {
        panic!("one compilation, not {}", seen.len());
    };
    assert_eq!(seen.model, pinned_model());
    assert_eq!(seen.manifest, PINNED_MANIFEST);
    assert_eq!(seen.reference_time, PINNED_REFERENCE_TIME);
    assert_eq!(seen.time_zone, PINNED_TIME_ZONE);
    assert_eq!(seen.subject, "company:alice");
    assert_eq!(seen.roles, BTreeSet::from(["analyst".to_owned()]));
    assert_eq!(seen.attributes["region"], "north");
    assert_eq!(seen.actor.as_deref(), Some("agent-9"));
    let RequestForm::Query(query) = &seen.question else {
        panic!("the query form");
    };
    assert_eq!(query["metrics"], json!(["sales.n"]));
    assert_eq!(harness.regeneration.history.unseals(), 1);
}

#[test]
fn rcp_6_6_the_full_receipt_is_recorded_before_it_is_delivered() {
    let harness = kept();
    full(&harness, FIRST).unwrap();
    let mut filter = Map::new();
    filter.insert("request_id".to_owned(), json!(FIRST));
    assert_eq!(reads(&harness), [(ReadAction::GetFullReceipt, filter)]);
    let harness = kept();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(code(full(&harness, FIRST)), "ACC_AUD_UNAVAILABLE");
}

#[test]
fn rcp_6_5a_the_technical_receipt_masks_every_parameter() {
    let harness = kept();
    let answer = technical(&harness, FIRST).unwrap();
    let members: Vec<&str> = answer.keys().map(String::as_str).collect();
    assert_eq!(
        members,
        [
            "executor",
            "outcome",
            "parameters",
            "receipt",
            "regeneration_notice",
            "sql",
            "timings_ms",
        ]
    );
    assert_eq!(
        answer["sql"],
        "SELECT count(*) AS n FROM sales.orders WHERE region = $1"
    );
    assert_eq!(
        answer["parameters"],
        json!([{"position": 1, "logical_type": {"kind": "string"}, "value": "<masked>"}])
    );
    assert_eq!(
        answer["executor"],
        json!({"dialect": "test", "data_source": "warehouse"})
    );
    assert_eq!(answer["outcome"], json!({"status": "ok", "code": null}));
    assert_eq!(
        answer["timings_ms"],
        json!({"receive": 1, "compile": 2, "execute": 7})
    );
    let mut filter = Map::new();
    filter.insert("request_id".to_owned(), json!(FIRST));
    assert_eq!(reads(&harness), [(ReadAction::GetTechnicalReceipt, filter)]);
}

#[test]
fn rcp_6_5a_without_an_end_record_the_timings_and_outcome_are_null() {
    let harness = Harness::new();
    let mut kept = Kept::new(FIRST, 7);
    kept.end = None;
    harness.keep(&kept);
    let answer = technical(&harness, FIRST).unwrap();
    assert_eq!(answer["timings_ms"], Value::Null);
    assert_eq!(answer["outcome"], Value::Null);
}

#[test]
fn rcp_6_5a_a_failure_after_the_receipt_is_the_outcome_code() {
    let harness = Harness::new();
    let mut kept = Kept::new(FIRST, 7);
    kept.end = Some(json!({"status": "error", "code": "ACC_AUD_UNAVAILABLE"}));
    harness.keep(&kept);
    let answer = technical(&harness, FIRST).unwrap();
    assert_eq!(
        answer["outcome"],
        json!({"status": "error", "code": "ACC_AUD_UNAVAILABLE"})
    );
}

#[test]
fn rcp_5_2_a_plan_that_does_not_match_with_the_same_compiler_fails_with_an_alarm() {
    let harness = kept();
    *harness.compiler.plan_hash.lock().unwrap() = Some("e".repeat(64));
    assert_eq!(code(full(&harness, FIRST)), "ACC_RCP_REGENERATION_MISMATCH");
    let alarms: Vec<&str> = harness
        .audit
        .events()
        .iter()
        .filter_map(|event| match event {
            AuditEvent::Alarm(alarm) => Some(alarm.alarm_type),
            _ => None,
        })
        .collect();
    assert_eq!(alarms, ["regeneration_mismatch"]);
    assert_eq!(reads(&harness).len(), 0, "nothing is delivered");
}

#[test]
fn rcp_5_2_another_compiler_version_is_delivered_with_its_notice_and_no_alarm() {
    let harness = kept();
    *harness.compiler.plan_hash.lock().unwrap() = Some("e".repeat(64));
    *harness.compiler.producer.lock().unwrap() = Some("compiler 2.0.0".to_owned());
    let answer = full(&harness, FIRST).unwrap();
    assert_eq!(answer["regeneration_notice"], "other_compiler_version");
    let alarms = harness
        .audit
        .events()
        .iter()
        .filter(|event| matches!(event, AuditEvent::Alarm(_)))
        .count();
    assert_eq!(alarms, 0);
}

#[test]
fn rcp_5_2a_a_model_version_that_cannot_be_read_delivers_nothing() {
    let harness = kept();
    harness.regeneration.versions.0.lock().unwrap().clear();
    assert_eq!(
        code(full(&harness, FIRST)),
        "ACC_RCP_REGENERATION_UNAVAILABLE"
    );
    assert_eq!(
        code(technical(&harness, FIRST)),
        "ACC_RCP_REGENERATION_UNAVAILABLE"
    );
    assert_eq!(reads(&harness).len(), 0);
    assert_eq!(harness.compiler.calls(), 0);
}

#[test]
fn rcp_5_2a_a_publication_that_cannot_be_read_delivers_nothing() {
    let harness = kept();
    harness.regeneration.adoptions.0.lock().unwrap().clear();
    assert_eq!(
        code(full(&harness, FIRST)),
        "ACC_RCP_REGENERATION_UNAVAILABLE"
    );
    assert_eq!(reads(&harness).len(), 0);
}

#[test]
fn rcp_6_4a_a_request_that_is_not_kept_is_not_found() {
    let harness = kept();
    for requested in ["0193a1b2-7c3d-7e4f-8a5b-000000000002", "not-a-request-id"] {
        assert_eq!(code(full(&harness, requested)), "ACC_RCP_NOT_FOUND");
        assert_eq!(code(technical(&harness, requested)), "ACC_RCP_NOT_FOUND");
    }
    harness
        .regeneration
        .history
        .requests
        .lock()
        .unwrap()
        .clear();
    assert_eq!(code(full(&harness, FIRST)), "ACC_RCP_NOT_FOUND");
    assert_eq!(reads(&harness).len(), 0);
    assert_eq!(harness.regeneration.history.unseals(), 0);
}

#[test]
fn aud_5_3_no_answer_holds_a_value_of_the_sealed_part() {
    let harness = Harness::new();
    let mut kept = Kept::new(FIRST, 7);
    kept.body = r#"{"contract":"accipiter.request","contract_version":"1.0.0","query":{"metrics":["sales.n"],"where":"orders.email = 'ana@example.com'"}}"#.to_owned();
    kept.identity
        .attributes
        .insert("zone".to_owned(), json!("zone-secret-7731"));
    harness.keep(&kept);
    for answer in [full(&harness, FIRST), technical(&harness, FIRST)] {
        let text = serde_json::to_string(&answer.unwrap()).unwrap();
        assert!(!text.contains("ana@example.com"), "{text}");
        assert!(!text.contains("zone-secret-7731"), "{text}");
        assert!(!text.contains("north"), "{text}");
    }
}

#[test]
fn rcp_5_2_a_request_that_no_longer_compiles_with_the_same_compiler_is_a_mismatch() {
    let harness = kept();
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Internal);
    assert_eq!(code(full(&harness, FIRST)), "ACC_RCP_REGENERATION_MISMATCH");
    assert_eq!(alarms(&harness), ["regeneration_mismatch"]);
    assert_eq!(reads(&harness).len(), 0);
}

#[test]
fn rcp_5_2a_a_request_that_no_longer_compiles_with_another_compiler_is_unavailable() {
    let harness = kept();
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Internal);
    *harness.compiler.producer.lock().unwrap() = Some("compiler 2.0.0".to_owned());
    assert_eq!(
        code(technical(&harness, FIRST)),
        "ACC_RCP_REGENERATION_UNAVAILABLE"
    );
    assert_eq!(alarms(&harness).len(), 0);
    assert_eq!(reads(&harness).len(), 0);
}

/// The types of the alarms recorded.
fn alarms(harness: &Harness) -> Vec<&'static str> {
    harness
        .audit
        .events()
        .iter()
        .filter_map(|event| match event {
            AuditEvent::Alarm(alarm) => Some(alarm.alarm_type),
            _ => None,
        })
        .collect()
}

#[test]
fn rcp_6_5a_a_value_the_compiler_ties_to_no_personal_field_is_shown() {
    let harness = kept();
    *harness.compiler.parameter_value.lock().unwrap() = Some(json!("North"));
    let answer = technical(&harness, FIRST).unwrap();
    assert_eq!(
        answer["parameters"],
        json!([{"position": 1, "logical_type": {"kind": "string"}, "value": "North"}])
    );
}

#[test]
fn rcp_5_2a_a_request_is_compiled_again_for_every_type_of_user() {
    for user_type in [UserType::External, UserType::Machine] {
        let harness = Harness::new();
        let mut kept = Kept::new(FIRST, 7);
        kept.identity.user_type = user_type;
        harness.keep(&kept);
        full(&harness, FIRST).unwrap();
        let seen = harness.compiler.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
    }
}

#[test]
fn rcp_6_4_a_store_that_does_not_answer_gives_no_level() {
    let harness = kept();
    harness.kept.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(code(full(&harness, FIRST)), "ACC_OPS_STORAGE_UNAVAILABLE");
    let harness = kept();
    let history = &harness.regeneration.history;
    history.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(code(full(&harness, FIRST)), "ACC_AUD_UNAVAILABLE");
}
