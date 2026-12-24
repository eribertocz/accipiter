//! Freshness through the core: the clock of Accipiter, the manifest it pins, never the data
//! (DIS-6).

#![cfg(test)]

mod query_support;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::{DiscoverChecked, DiscoverFunction, Freshness};
use accipiter_ports::{
    ActiveModelState, AuditEvent, CompileDiagnostic, CompileFailure, DescribeAnswer,
    DescribeFailure, PublicationState, Status, UtcTimestamp,
};
use query_support::{Harness, MANIFEST, PINNED_MANIFEST, RECEIVED_AT, identity};

const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";

fn run(harness: &Harness, ticket: Option<&SessionTicket>) -> Result<Freshness, Box<ErrorDocument>> {
    let request_id = harness.path.first_stages().start().unwrap();
    let received =
        harness
            .path
            .received_discover(request_id, Door::Api, DiscoverFunction::new("freshness"));
    let caller = identity();
    let answer = harness.path.freshness(&received, &caller, || {
        Ok(DiscoverChecked {
            ticket: ticket.cloned(),
            request: (),
        })
    });
    harness.runtime.block_on(answer)
}

#[test]
fn dis_6_1_the_freshness_is_of_the_pinned_publication_at_the_clock_of_accipiter() {
    let harness = Harness::new();
    let answer = run(&harness, None).unwrap();
    let (manifest, published_at) = answer.publication.unwrap();
    assert_eq!(manifest.as_str(), MANIFEST);
    assert_eq!(published_at, "2027-01-15T06:00:00Z");
    assert_eq!(answer.datasets.len(), 1);
    let now = UtcTimestamp::from_unix_nanoseconds(RECEIVED_AT);
    let asked = harness.discover.freshness_asked.lock().unwrap().clone();
    assert_eq!(asked, [(now, 1)]);
    let ticket = SessionTicket::try_from(TICKET.to_owned()).unwrap();
    let pinned = run(&harness, Some(&ticket)).unwrap().publication.unwrap();
    assert_eq!(pinned.0.as_str(), PINNED_MANIFEST);
}

#[test]
fn dis_6_2_freshness_queries_no_data_and_has_one_record() {
    let harness = Harness::new();
    run(&harness, None).unwrap();
    assert_eq!(harness.compiler.calls(), 0);
    assert_eq!(harness.executor.executions(), 0);
    let events = harness.audit.events();
    let [AuditEvent::DiscoverEnd(end)] = events.as_slice() else {
        panic!("one end record, not {events:?}");
    };
    assert_eq!((end.action, &end.status), ("freshness", &Status::Ok));
}

// Covers: behavior/discover/values-and-freshness.md#18
#[test]
fn dis_6_1a_row_18_without_a_publication_the_answer_is_empty() {
    let harness = Harness::with_publication(PublicationState::None);
    let answer = run(&harness, None).unwrap();
    assert_eq!(answer.publication, None);
    assert_eq!(answer.datasets, Vec::new());
    assert_eq!(harness.discover.describer.calls(), []);
}

#[test]
fn dis_1_8_without_an_active_model_freshness_is_refused() {
    let harness = Harness::with_publication(PublicationState::None);
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    let refused = run(&harness, None).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_REC_NO_ACTIVE_MODEL");
}

#[test]
fn dis_6_1_a_description_that_cannot_be_read_is_an_unexpected_failure() {
    let harness = Harness::new();
    let describer = &harness.discover.describer;
    describer.answer('a', Ok(DescribeAnswer::Unreadable));
    assert_eq!(
        run(&harness, None).unwrap_err().code.as_str(),
        "ACC_INTERNAL"
    );
}

#[test]
fn rec_6_6_a_context_the_compiler_does_not_admit_leaves_its_warnings_in_the_record() {
    let harness = Harness::new();
    let rejected = CompileFailure::Rejected {
        diagnostics: vec![CompileDiagnostic {
            code: "RSEC-01".to_owned(),
            message: "The security context is not admitted.".to_owned(),
            location: None,
        }],
        warnings: vec!["WMOD-01".to_owned()],
    };
    let describer = &harness.discover.describer;
    describer.answer('a', Err(DescribeFailure::Compiler(rejected)));
    let error = run(&harness, None).unwrap_err();
    assert_eq!(error.code.as_str(), "RSEC-01");
    let events = harness.audit.events();
    let [AuditEvent::DiscoverEnd(end)] = events.as_slice() else {
        panic!("one end record, not {events:?}");
    };
    let code = "RSEC-01".into();
    assert_eq!(end.status, Status::Error { code });
    assert_eq!(end.warnings, ["WMOD-01"]);
}
