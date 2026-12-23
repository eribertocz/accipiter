//! The path every discover function that executes no query takes, with test implementations of
//! the interfaces and a work given by the test: its order, its pin, its one record and its
//! refusals (LIM-3.1, REC-5.3, AUD-2.1a, AUD-3.2).

#![cfg(test)]

mod query_support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::{DiscoverAsked, DiscoverPin, DiscoverReceived, QueryPath};
use accipiter_ports::{
    ActiveModelState, AuditEvent, DiscoverEnd, LimitRejection, PublicationState, Scope, Status,
};
use query_support::{
    Harness, MANIFEST, ORIGIN, PINNED_MANIFEST, SESSION_ID, header, identity, model,
};
use serde_json::{Map, Value, json};

const ACTION: &str = "searchCatalog";
const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";
/// A searched text, which no log and no error may hold.
const SEARCHED: &str = "searched-text-6620";

fn received(path: &QueryPath) -> DiscoverReceived {
    let request_id = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
    path.received_discover(request_id, Door::Api, ACTION)
}

fn ticket() -> SessionTicket {
    SessionTicket::try_from(TICKET.to_owned()).unwrap()
}

fn body() -> Map<String, Value> {
    let body = json!({"text": SEARCHED, "session": TICKET});
    body.as_object().unwrap().clone()
}

/// The model and the manifest the work is given, and the session.
fn pinned(pin: &DiscoverPin) -> (String, Option<String>, Option<String>) {
    let manifest = pin.adopted().ok();
    (
        pin.model.version().as_str().to_owned(),
        manifest.map(|adopted| adopted.manifest_id().as_str().to_owned()),
        pin.session_id.as_ref().map(|id| id.as_str().to_owned()),
    )
}

type Answer = Result<(String, Option<String>, Option<String>), Box<ErrorDocument>>;

/// Runs a request that presents `ticket`; gives its answer and how many times its work ran.
fn run(harness: &Harness, ticket: Option<&SessionTicket>) -> (Answer, usize) {
    let (worked, body) = (AtomicUsize::new(0), body());
    let received = received(&harness.path);
    let asked = DiscoverAsked {
        rejected: None,
        ticket,
        body: Some(&body),
    };
    let answer = harness.runtime.block_on(harness.path.discover(
        &received,
        &identity(),
        asked,
        async |pin| {
            worked.fetch_add(1, Ordering::SeqCst);
            Ok(pinned(&pin))
        },
    ));
    if let Err(document) = &answer {
        assert_eq!(document.request_id, received.request_id().into());
        let written = serde_json::to_string(document).unwrap();
        assert!(!written.contains(SEARCHED), "{written}");
    }
    (answer, worked.into_inner())
}

/// The one event recorded.
fn end(harness: &Harness) -> DiscoverEnd {
    let events = harness.audit.events();
    assert!(
        !format!("{events:?}").contains(SEARCHED),
        "no value in a log"
    );
    match events.as_slice() {
        [AuditEvent::DiscoverEnd(end)] => (**end).clone(),
        other => panic!("one end record, not {other:?}"),
    }
}

fn exact(code: &'static str) -> Status {
    Status::Error { code: code.into() }
}

fn code(answer: Answer) -> String {
    answer.unwrap_err().code.as_str().to_owned()
}

#[test]
fn aud_2_1a_an_answer_has_one_end_record_with_its_purpose_function_and_model() {
    let harness = Harness::new();
    let (answer, worked) = run(&harness, None);
    let expected = ("a".repeat(64), Some(MANIFEST.to_owned()), None);
    assert_eq!(answer.unwrap(), expected);
    assert_eq!(worked, 1);
    let end = end(&harness);
    assert_eq!(end.context.purpose, Purpose::Discover);
    assert_eq!(end.action, ACTION);
    assert_eq!(end.model.as_ref(), Some(model('a').version()));
    assert_eq!(end.status, Status::Ok);
    assert!(end.context.session_id.is_none());
    let stages: Vec<&String> = end.timings_ms.keys().collect();
    assert_eq!(stages, ["limit", "pin"]);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn aud_3_2_the_end_record_seals_the_body_without_its_ticket_and_the_security_context() {
    let harness = Harness::new();
    run(&harness, None).0.unwrap();
    let document = end(&harness).sealed.unwrap().document();
    assert_eq!(document["request"], json!({"text": SEARCHED}));
    assert_eq!(document["security_context"]["subject"], "company:alice");
}

#[test]
fn ses_2_8_a_ticket_pins_the_model_and_the_publication_of_its_session() {
    let harness = Harness::new();
    let (answer, _) = run(&harness, Some(&ticket()));
    let expected = (
        "b".repeat(64),
        Some(PINNED_MANIFEST.to_owned()),
        Some(SESSION_ID.to_owned()),
    );
    assert_eq!(answer.unwrap(), expected);
    let end = end(&harness);
    assert_eq!(end.model.as_ref(), Some(model('b').version()));
    assert_eq!(end.context.session_id.unwrap().as_str(), SESSION_ID);
}

#[test]
fn ses_2_6_a_refused_ticket_is_recorded_with_its_exact_cause_and_no_work_runs() {
    let harness = Harness::new();
    harness
        .sessions
        .refuse_pin(ErrorCode::SesTicketInvalid, "ACC_SES_TICKET_SIGNATURE");
    let (answer, worked) = run(&harness, Some(&ticket()));
    assert_eq!(
        (code(answer).as_str(), worked),
        ("ACC_SES_TICKET_INVALID", 0)
    );
    let first = end(&harness);
    assert_eq!(first.status, exact("ACC_SES_TICKET_SIGNATURE"));
    assert!(first.context.session_id.is_none() && first.model.is_none());
    let harness = Harness::new();
    harness.sessions.refuse_valid_pin(ErrorCode::SesExpired);
    assert_eq!(code(run(&harness, Some(&ticket())).0), "ACC_SES_EXPIRED");
    let valid = end(&harness);
    assert_eq!(valid.context.session_id.unwrap().as_str(), SESSION_ID);
}

#[test]
fn lim_3_1_a_request_over_the_limits_is_refused_before_any_work() {
    let harness = Harness::new();
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Concurrency);
    let (answer, worked) = run(&harness, Some(&ticket()));
    assert_eq!((code(answer).as_str(), worked), ("ACC_LIM_CONCURRENCY", 0));
    assert!(harness.sessions.pins.lock().unwrap().is_empty());
    let end = end(&harness);
    assert_eq!(end.status, exact("ACC_LIM_CONCURRENCY"));
    assert!(end.model.is_none());
    assert!(end.sealed.is_some(), "a refused body is sealed too");
}

#[test]
fn aud_2_3_a_request_over_the_rate_is_counted_in_the_record_of_its_origin() {
    let harness = Harness::new();
    let received = received(&harness.path);
    let identity = harness
        .runtime
        .block_on(
            harness
                .path
                .identify_discover(&received, ORIGIN, header("valid")),
        )
        .unwrap();
    let wait = LimitRejection::Rate {
        retry_after_seconds: 3,
    };
    *harness.limits.refusal.lock().unwrap() = Some(wait);
    let answer = harness.runtime.block_on(harness.path.discover(
        &received,
        &identity,
        DiscoverAsked::default(),
        async |pin| Ok(pinned(&pin)),
    ));
    assert_eq!(code(answer), "ACC_LIM_RATE");
    assert_eq!(harness.audit.events().len(), 0);
    assert_eq!(harness.audit.grouped.lock().unwrap().len(), 1);
}

#[test]
fn rec_5_3_without_an_active_model_no_work_runs_and_the_slot_is_released() {
    let harness = Harness::new();
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    let (answer, worked) = run(&harness, None);
    assert_eq!(
        (code(answer).as_str(), worked),
        ("ACC_REC_NO_ACTIVE_MODEL", 0)
    );
    assert_eq!(end(&harness).status, exact("ACC_REC_NO_ACTIVE_MODEL"));
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn rec_5_3_a_work_that_needs_a_publication_is_refused_without_one() {
    let harness = Harness::with_publication(PublicationState::None);
    let received = received(&harness.path);
    let answer = harness.runtime.block_on(harness.path.discover(
        &received,
        &identity(),
        DiscoverAsked::default(),
        async |pin| pin.adopted().map(|_| pinned(&pin)),
    ));
    assert_eq!(code(answer), "ACC_REC_NO_DATA_PUBLICATION");
    let end = end(&harness);
    assert_eq!(end.status, exact("ACC_REC_NO_DATA_PUBLICATION"));
    assert_eq!(end.model.as_ref(), Some(model('a').version()));
    assert!(end.sealed.is_none(), "a request without a body seals none");
    let (answer, _) = run(&Harness::with_publication(PublicationState::None), None);
    assert_eq!(answer.unwrap().1, None, "the path itself needs none");
}

#[test]
fn aud_1_1_an_answer_whose_record_is_not_confirmed_is_not_given() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let (answer, worked) = run(&harness, None);
    assert_eq!((code(answer).as_str(), worked), ("ACC_AUD_UNAVAILABLE", 1));
    assert_eq!(harness.audit.events().len(), 0);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn aud_2_2_a_rejected_token_and_a_missing_scope_have_the_one_record_of_the_function() {
    let harness = Harness::new();
    let rejected = received(&harness.path);
    let path = &harness.path;
    let refused = path.identify_discover(&rejected, ORIGIN, header("forged"));
    assert!(harness.runtime.block_on(refused).is_err());
    let first = end(&harness);
    assert_eq!(first.action, ACTION);
    assert_eq!(first.status, exact("ACC_IDN_SIGNATURE_INVALID"));
    assert!(first.context.identity.is_none());
    let harness = Harness::new();
    let (path, lacking) = (&harness.path, received(&harness.path));
    let caller = identity();
    let checked = path.require_discover_scopes(&lacking, &caller, &[Scope::Query]);
    assert!(harness.runtime.block_on(checked).is_ok());
    assert_eq!(harness.audit.events().len(), 0);
    let scopes = [Scope::Query, Scope::Discover];
    let checked = path.require_discover_scopes(&lacking, &caller, &scopes);
    assert!(harness.runtime.block_on(checked).is_err());
    let second = end(&harness);
    assert_eq!(second.status, exact("ACC_IDN_SCOPE_INSUFFICIENT"));
    assert!(second.context.identity.is_some());
}

#[test]
fn rec_5_2_64_requests_at_once_get_the_answers_of_one_at_a_time() {
    let alone =
        [None, Some(ticket())].map(|ticket| run(&Harness::new(), ticket.as_ref()).0.unwrap());
    let harness = Harness::new();
    let path = Arc::new(harness.path);
    let together = Arc::new(tokio::sync::Barrier::new(64));
    let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    runtime.block_on(async {
        let requests: Vec<_> = (0..64_usize)
            .map(|number| {
                let (path, together) = (Arc::clone(&path), Arc::clone(&together));
                tokio::spawn(async move {
                    let ticket = (number % 2 == 1).then(ticket);
                    let received = received(&path);
                    let asked = DiscoverAsked {
                        rejected: None,
                        ticket: ticket.as_ref(),
                        body: None,
                    };
                    // The work of every request waits for that of the others: nothing is
                    // locked meanwhile.
                    path.discover(&received, &identity(), asked, |pin| async move {
                        together.wait().await;
                        Ok(pinned(&pin))
                    })
                    .await
                })
            })
            .collect();
        for (number, request) in requests.into_iter().enumerate() {
            assert_eq!(request.await.unwrap().unwrap(), alone[number % 2]);
        }
    });
    assert_eq!(harness.audit.events().len(), 64);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 64);
}
