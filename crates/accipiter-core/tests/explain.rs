//! The explanation of a question through the core: checked and pinned as a query, never executed,
//! with its `audit_read` record (DIS-8.1, DIS-8.1a).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::AccipiterError;
use accipiter_core::DiscoverFunction;
use accipiter_ports::{
    ActiveModelState, AuditEvent, CompileDiagnostic, CompileFailure, LimitRejection,
    PublicationState, ReadAction, Status,
};
use query_support::{EXPLANATION, Harness, SESSION_ID, identity, query_body, request};
use serde_json::{Map, Value};

const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";
/// A value of the question, which only a sealed part may hold.
const VALUE: &str = "person-6620";

type Answer = Result<Vec<u8>, Box<ErrorDocument>>;

/// The request to explain, with a personal value in a filter.
fn asked() -> Request {
    request(&query_body(r#","time_zone":"America/La_Paz""#))
}

fn body(request: &Request) -> Map<String, Value> {
    let mut body = serde_json::to_value(request).unwrap();
    body["query"]["filters"] = VALUE.into();
    body.as_object().unwrap().clone()
}

fn run(harness: &Harness, request: &Request, valid: bool) -> Answer {
    let request_id = harness.path.first_stages().start().unwrap();
    let function = DiscoverFunction::read(ReadAction::Explain);
    let received = harness
        .path
        .received_discover(request_id, Door::Api, function);
    let (caller, body) = (identity(), body(request));
    let check = || {
        if valid {
            Ok(request.clone())
        } else {
            let error = AccipiterError::new(ErrorCode::RecRequestMalformed, request_id);
            Err(Box::new(error.document().unwrap()))
        }
    };
    let answer = harness.path.explain(&received, &caller, Some(&body), check);
    let answer = harness.runtime.block_on(answer);
    let events = format!("{:?}", harness.audit.events());
    assert!(!events.contains(VALUE), "no value in the clear");
    answer.map(accipiter_ports::CompilerDocument::into_bytes)
}

fn code(answer: Answer) -> String {
    answer.unwrap_err().code.as_str().to_owned()
}

/// The one record, an `audit_read` one with the request sealed.
fn assert_read(harness: &Harness) {
    let events = harness.audit.events();
    let [AuditEvent::AuditRead(read)] = events.as_slice() else {
        panic!("one read record, not {events:?}");
    };
    assert_eq!(read.action, ReadAction::Explain);
    assert_eq!(read.filter, Map::new());
    let sealed = read.sealed.as_ref().unwrap().document();
    assert_eq!(sealed["request"]["query"]["filters"], VALUE);
}

/// The code of the one end record, of a request refused before its work.
fn assert_refused(harness: &Harness, code: &'static str) {
    let events = harness.audit.events();
    let [AuditEvent::DiscoverEnd(end)] = events.as_slice() else {
        panic!("one end record, not {events:?}");
    };
    let exact = Status::Error { code: code.into() };
    assert_eq!((end.action, &end.status), ("explain", &exact));
}

#[test]
fn dis_8_1a_the_explanation_is_that_of_the_compiler_and_nothing_executes() {
    let harness = Harness::new();
    let request = asked();
    assert_eq!(run(&harness, &request, true).unwrap(), EXPLANATION);
    let explained = harness.discover.explained.lock().unwrap().clone();
    let expected = (
        request.form,
        "a".repeat(64),
        "America/La_Paz".to_owned(),
        "company:alice".to_owned(),
    );
    assert_eq!(explained, [expected]);
    assert_eq!(harness.compiler.calls(), 0);
    assert_eq!(harness.executor.executions(), 0);
    assert_read(&harness);
}

#[test]
fn dis_8_1a_an_error_of_compilation_is_that_of_a_query_with_a_read_record() {
    let harness = Harness::new();
    *harness.discover.explain_failure.lock().unwrap() = Some(CompileFailure::Rejected {
        diagnostics: vec![CompileDiagnostic {
            code: "EQRY-07".to_owned(),
            message: "The filter is not valid.".to_owned(),
            location: Some("/filters/1".to_owned()),
        }],
        warnings: Vec::new(),
    });
    let error = run(&harness, &asked(), true).unwrap_err();
    assert_eq!(error.code.as_str(), "EQRY-07");
    assert_eq!(error.location.as_deref(), Some("/filters/1"));
    assert_read(&harness);
}

#[test]
fn dis_8_1_the_explanation_does_not_leave_without_its_record() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(code(run(&harness, &asked(), true)), "ACC_AUD_UNAVAILABLE");
}

#[test]
fn dis_1_7a_an_explain_rejected_before_its_work_has_an_end_record() {
    let harness = Harness::new();
    let refused = code(run(&harness, &asked(), false));
    assert_eq!(refused, "ACC_REC_REQUEST_MALFORMED");
    assert_refused(&harness, "ACC_REC_REQUEST_MALFORMED");
    let harness = Harness::with_publication(PublicationState::None);
    let refused = code(run(&harness, &asked(), true));
    assert_eq!(refused, "ACC_REC_NO_DATA_PUBLICATION");
    assert_refused(&harness, "ACC_REC_NO_DATA_PUBLICATION");
    let harness = Harness::new();
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    assert_eq!(
        code(run(&harness, &asked(), true)),
        "ACC_REC_NO_ACTIVE_MODEL"
    );
    assert_refused(&harness, "ACC_REC_NO_ACTIVE_MODEL");
}

#[test]
fn dis_1_8_an_explain_is_limited_before_its_body_is_read() {
    let harness = Harness::new();
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 17,
    });
    let error = run(&harness, &asked(), false).unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_LIM_RATE");
    assert_eq!(error.retry_after_seconds, Some(17));
    *harness.limits.refusal.lock().unwrap() = None;
    run(&harness, &asked(), true).unwrap();
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn dis_2_6_an_explain_with_a_ticket_reads_the_model_of_its_session() {
    let harness = Harness::new();
    let ticket = SessionTicket::try_from(TICKET.to_owned()).unwrap();
    let mut request = request(&query_body(""));
    request.session = Some(ticket);
    run(&harness, &request, true).unwrap();
    let explained = harness.discover.explained.lock().unwrap().clone();
    assert_eq!(explained[0].1, "b".repeat(64));
    let events = harness.audit.events();
    let [AuditEvent::AuditRead(read)] = events.as_slice() else {
        panic!("one read record, not {events:?}");
    };
    let sealed = read.sealed.as_ref().unwrap().document();
    assert!(sealed["request"].get("session").is_none(), "{SESSION_ID}");
}
