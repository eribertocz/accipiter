//! "Values of a field" through the whole request path, with test implementations of the
//! interfaces: its question, its checks in order, its records and its receipt (DIS-5, DIS-1.7a,
//! DIS-3.1c).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::RequestForm;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_core::{DiscoverChecked, DiscoverFunction, DiscoverReceived, ResultItem};
use accipiter_ports::{
    ActiveModelState, AuditEvent, CompileDiagnostic, CompileFailure, DescribeAnswer,
    DescribeFailure, DiscoverEnd, ExecutionFailure, LimitRejection, PublicationState, RequestStart,
    Scope, Status, ValuesAsked, ValuesRefusal,
};
use query_support::{
    Behavior, Harness, MANIFEST, PINNED_MANIFEST, SESSION_ID, VALUES_MAX, drain, error_code,
    identity, model, publication_of, receipt, table,
};
use serde_json::{Map, Value, json};

const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";
/// A text of the user, which only a sealed part may hold.
const TEXT: &str = "north-6620";

fn body() -> Map<String, Value> {
    let body = json!({"field": "ZONES.NAME", "contains": TEXT, "session": TICKET});
    body.as_object().unwrap().clone()
}

fn asked(limit: u32) -> ValuesAsked {
    ValuesAsked {
        field: "ZONES.NAME".to_owned(),
        contains: Some(TEXT.to_owned()),
        filter: None,
        limit,
    }
}

fn received(harness: &Harness) -> DiscoverReceived {
    let request_id = harness.path.first_stages().start().unwrap();
    harness
        .path
        .received_discover(request_id, Door::Api, DiscoverFunction::new("fieldValues"))
}

type Outcome = Result<Vec<ResultItem>, Box<ErrorDocument>>;

fn invalid(request_id: RequestId) -> Box<ErrorDocument> {
    let error = AccipiterError::new(ErrorCode::DisRequestInvalid, request_id);
    Box::new(error.with_location("/limit".to_owned()).document().unwrap())
}

/// Runs the values of `ZONES.NAME` with `ticket`; the body is not valid when `valid` is false.
fn run(harness: &Harness, ticket: Option<&SessionTicket>, valid: bool) -> Outcome {
    let (received, body) = (received(harness), body());
    let request_id = received.request_id();
    let outcome = harness.runtime.block_on(async {
        let caller = identity();
        let stream = harness
            .path
            .field_values(&received, &caller, Some(&body), |settings| {
                assert_eq!(settings.values_max, VALUES_MAX);
                if valid {
                    Ok(DiscoverChecked {
                        ticket: ticket.cloned(),
                        request: asked(settings.values_max),
                    })
                } else {
                    Err(invalid(request_id))
                }
            })
            .await?;
        Ok(drain(stream).await)
    });
    harness.settle();
    let events = format!("{:?}", harness.audit.events());
    assert!(!events.contains(TEXT), "no text of the user in the clear");
    outcome
}

fn code(outcome: Outcome) -> String {
    outcome.unwrap_err().code.as_str().to_owned()
}

/// The one record of a request refused before it started.
fn refused(harness: &Harness) -> DiscoverEnd {
    match harness.audit.events().as_slice() {
        [AuditEvent::DiscoverEnd(end)] => (**end).clone(),
        other => panic!("one end record, not {other:?}"),
    }
}

fn starts(harness: &Harness) -> Vec<RequestStart> {
    let events = harness.audit.events();
    let starts = events.into_iter().filter_map(|event| match event {
        AuditEvent::RequestStart(start) => Some(*start),
        _ => None,
    });
    starts.collect()
}

#[test]
fn dis_5_1_values_are_a_query_with_its_question_records_and_receipt() {
    let harness = Harness::new();
    let items = run(&harness, None, true).unwrap();
    assert!(receipt(&items).is_some());
    let seen = harness.compiler.seen.lock().unwrap().clone();
    let question = json!({"dimensions": ["ZONES.NAME"]});
    let question = question.as_object().unwrap().clone();
    assert_eq!(seen[0].question, RequestForm::Query(question.clone()));
    assert_eq!(seen[0].subject, "company:alice");
    assert_eq!(seen[0].manifest, MANIFEST);
    assert_eq!(harness.limits.admitted.load(Ordering::SeqCst), 1);
    assert_eq!(harness.executor.executions(), 1);
    let events = harness.audit.events();
    let [AuditEvent::RequestStart(start), AuditEvent::RequestEnd(end)] = events.as_slice() else {
        panic!("a start and an end record, not {events:?}");
    };
    for context in [&start.context, &end.context] {
        assert_eq!(context.purpose, Purpose::Discover);
        assert_eq!(context.action, Some("fieldValues"));
    }
    assert_eq!(end.status, Status::Ok);
    let sealed = start.sealed.as_ref().unwrap().document();
    assert_eq!(sealed["request"]["query"], Value::Object(question));
    assert_eq!(sealed["request"]["contract"], "accipiter.request");
    assert_eq!(
        *harness.discover.values_asked.lock().unwrap(),
        [asked(VALUES_MAX)]
    );
}

#[test]
fn dis_2_6_a_ticket_pins_the_model_the_field_is_looked_for_in() {
    let harness = Harness::new();
    let ticket = SessionTicket::try_from(TICKET.to_owned()).unwrap();
    run(&harness, Some(&ticket), true).unwrap();
    let describer = &harness.discover.describer;
    assert_eq!(describer.calls(), [('b', false)]);
    assert_eq!(*describer.subjects.lock().unwrap(), ["company:alice"]);
    let start = starts(&harness).remove(0);
    assert_eq!(start.pinned.unwrap().manifest_id, PINNED_MANIFEST);
    assert_eq!(start.context.session_id.unwrap().as_str(), SESSION_ID);
    let sealed = start.sealed.unwrap().document();
    assert!(sealed["request"].get("session").is_none());
}

#[test]
fn dis_5_3a_a_field_out_of_the_catalog_is_not_found_before_it_is_compiled() {
    let harness = Harness::new();
    *harness.discover.values_refusal.lock().unwrap() = Some(ValuesRefusal::NotFound);
    let error = run(&harness, None, true).unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_DIS_NOT_FOUND");
    assert_eq!(error.location, None);
    assert_eq!(harness.compiler.calls(), 0);
    let end = refused(&harness);
    assert_eq!(end.action, "fieldValues");
    assert_eq!(end.model.as_ref(), Some(model('a').version()));
    let sealed = end.sealed.unwrap().document();
    assert_eq!(
        sealed["request"],
        json!({"field": "ZONES.NAME", "contains": TEXT})
    );
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn dis_5_3b_contains_over_another_type_is_invalid_on_contains() {
    let harness = Harness::new();
    *harness.discover.values_refusal.lock().unwrap() = Some(ValuesRefusal::ContainsNotText);
    let error = run(&harness, None, true).unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_DIS_REQUEST_INVALID");
    assert_eq!(error.location.as_deref(), Some("/contains"));
    assert_eq!(harness.compiler.calls(), 0);
}

#[test]
fn dis_3_1c_the_limits_come_before_the_body_and_the_body_before_the_model() {
    let harness = Harness::new();
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    assert_eq!(code(run(&harness, None, false)), "ACC_DIS_REQUEST_INVALID");
    assert_eq!(refused(&harness).model, None);
    assert_eq!(code(run(&harness, None, true)), "ACC_REC_NO_ACTIVE_MODEL");
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 17,
    });
    assert_eq!(code(run(&harness, None, false)), "ACC_LIM_RATE");
    assert_eq!(harness.discover.describer.calls(), []);
}

#[test]
fn dis_1_8_without_a_publication_there_are_no_values() {
    let harness = Harness::with_publication(PublicationState::None);
    let refusal = code(run(&harness, None, true));
    assert_eq!(refusal, "ACC_REC_NO_DATA_PUBLICATION");
}

fn rejected() -> CompileFailure {
    CompileFailure::Rejected {
        diagnostics: vec![CompileDiagnostic {
            code: "EQRY-07".to_owned(),
            message: "The filter is not valid.".to_owned(),
            location: Some("/filters/1".to_owned()),
        }],
        warnings: vec!["WMOD-01".to_owned()],
    }
}

#[test]
fn dis_5_3_a_filter_the_compiler_rejects_answers_its_own_error() {
    let harness = Harness::new();
    *harness.compiler.failure.lock().unwrap() = Some(rejected());
    let error = run(&harness, None, true).unwrap_err();
    assert_eq!(error.code.as_str(), "EQRY-07");
    let code = "EQRY-07".into();
    let end = refused(&harness);
    assert_eq!(end.status, Status::Error { code });
    assert_eq!(end.warnings, ["WMOD-01"], "REC-6.6");
}

#[test]
fn dis_1_8_a_context_the_compiler_does_not_admit_answers_what_a_query_gets() {
    let harness = Harness::new();
    let set = |answer| harness.discover.describer.answer('a', answer);
    set(Err(DescribeFailure::Compiler(rejected())));
    assert_eq!(code(run(&harness, None, true)), "EQRY-07");
    set(Err(DescribeFailure::Compiler(CompileFailure::Internal)));
    assert_eq!(code(run(&harness, None, true)), "ACC_INTERNAL");
    set(Ok(DescribeAnswer::Unreadable));
    assert_eq!(code(run(&harness, None, true)), "ACC_INTERNAL");
}

#[test]
fn ses_7_5_the_retry_writes_the_question_again_over_what_it_pins() {
    let harness = Harness::new();
    harness.executor.set(Behavior::Fail(
        Vec::new(),
        ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
    ));
    let newer = publication_of(
        query_support::NEWER_MANIFEST,
        vec![table("orders", "sales.orders", Some("t-9"))],
    );
    harness.publication.adopt_after_next_read(newer);
    let items = run(&harness, None, true).unwrap();
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_EXD_VERSION_EXPIRED")
    );
    assert_eq!(harness.discover.values_asked.lock().unwrap().len(), 2);
    let starts = starts(&harness);
    assert_eq!(starts.len(), 2);
    assert!(
        starts
            .iter()
            .all(|start| start.context.action == Some("fieldValues"))
    );
}

#[test]
fn dis_5_2_without_either_scope_nothing_runs() {
    let harness = Harness::new();
    let received = received(&harness);
    for held in [Scope::Query, Scope::Discover] {
        let mut caller = identity();
        caller.scopes = std::iter::once(held).collect();
        let required = [Scope::Discover, Scope::Query];
        let checked = harness
            .path
            .require_every_discover_scope(&received, &caller, &required);
        assert!(harness.runtime.block_on(checked).is_err(), "{held:?} alone");
    }
}
