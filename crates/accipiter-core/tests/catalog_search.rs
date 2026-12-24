//! The search of the catalog of a user, with test implementations of the interfaces: the order of
//! its checks, its record, and what it reads (DIS-1.8, DIS-3.1c, DIS-4.5, DIS-4.6).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::common::Door;
use accipiter_contracts::discover::{DiscoverBody, SearchAnswer, SearchBody};
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::stage_one::RequestSizeLimit;
use accipiter_core::{DiscoverChecked, DiscoverFunction};
use accipiter_ports::{ActiveModelState, AuditEvent, DiscoverEnd, PublicationState, Status};
use query_support::{Harness, SESSION_ID, identity, model};
use serde_json::{Value, json};

fn search(harness: &Harness, body: &Value) -> Result<SearchAnswer, Box<ErrorDocument>> {
    let path = &harness.path;
    let request_id = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
    let function = DiscoverFunction::new("searchCatalog");
    let received = path.received_discover(request_id, Door::Api, function);
    let bytes = body.to_string().into_bytes();
    let read = SearchBody::read(&bytes, RequestSizeLimit::DEFAULT);
    let members = read.as_ref().ok().map(|(_, _, members)| members.clone());
    let (identity, languages) = (identity(), Some("de".to_owned()));
    let answer = path.search_catalog(
        &received,
        &identity,
        members.as_ref(),
        languages,
        |catalogs| {
            let (body, ticket, _) = read?;
            let request = catalogs.check_search(&body)?;
            Ok(DiscoverChecked { ticket, request })
        },
    );
    harness.runtime.block_on(answer)
}

/// The code and the location of the refusal of `body`.
fn refusal(harness: &Harness, body: &Value) -> (String, Option<String>) {
    let document = search(harness, body).unwrap_err();
    (document.code.as_str().to_owned(), document.location)
}

fn end(harness: &Harness) -> DiscoverEnd {
    let events = harness.audit.events();
    match events.last() {
        Some(AuditEvent::DiscoverEnd(end)) => (**end).clone(),
        other => panic!("an end record, not {other:?}"),
    }
}

#[test]
fn dis_4_6_a_search_has_one_end_record_with_its_text_sealed() {
    let harness = Harness::new();
    let body = json!({"text": "marker text", "limit": 5, "session": "ticket"});
    let answer = search(&harness, &body).unwrap();
    assert_eq!(answer.matches.len(), 1);
    assert_eq!(answer.language.as_str(), "de");
    assert_eq!(answer.model.as_str(), "b".repeat(64), "that of the session");
    assert_eq!(harness.audit.events().len(), 1);
    let mut end = end(&harness);
    assert_eq!((end.action, &end.status), ("searchCatalog", &Status::Ok));
    assert_eq!(end.context.purpose, Purpose::Discover);
    let session = end.context.session_id.clone().unwrap();
    assert_eq!(session.as_str(), SESSION_ID);
    let sealed = end.sealed.take().unwrap().document();
    let request = json!({"text": "marker text", "limit": 5});
    assert_eq!(sealed["request"], request);
    assert!(!format!("{end:?}").contains("marker"));
}

// Covers: behavior/discover/search.md#18
#[test]
fn dis_4_5_a_text_too_long_is_refused_before_the_model_is_read_and_is_sealed() {
    let harness = Harness::new();
    let long = json!({"text": "marker ".repeat(40), "cursor": "damaged"});
    let refused = search(&harness, &long).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_DIS_SEARCH_TOO_LONG");
    assert!(!format!("{refused:?}").contains("marker"));
    assert_eq!(harness.discover.describer.calls(), []);
    let end = end(&harness);
    assert!(end.model.is_none());
    assert_eq!(end.sealed.unwrap().document()["request"], long);
}

// Covers: behavior/discover/catalog.md#27
/// Each request fails a check and every later one; the first answers.
#[test]
fn dis_3_1c_the_first_check_of_a_search_that_fails_answers() {
    let harness = Harness::with_publication(PublicationState::None);
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    let typed = json!({"text": "a".repeat(201), "limit": "5", "cursor": 7});
    let at = |name: &str| {
        let location = Some(name.to_owned());
        ("ACC_DIS_REQUEST_INVALID".to_owned(), location)
    };
    assert_eq!(refusal(&harness, &typed), at("/limit"));
    let long = json!({"text": "a".repeat(201), "cursor": "damaged"});
    assert_eq!(refusal(&harness, &long).0, "ACC_DIS_SEARCH_TOO_LONG");
    let damaged = json!({"text": "energy", "cursor": "damaged"});
    assert_eq!(refusal(&harness, &damaged).0, "ACC_REC_NO_ACTIVE_MODEL");
    *harness.models.0.lock().unwrap() = ActiveModelState::Active(model('a'));
    assert_eq!(refusal(&harness, &damaged).0, "ACC_REC_NO_DATA_PUBLICATION");
    assert_eq!(harness.discover.describer.calls(), []);
    harness.publication.adopt(query_support::publication());
    assert_eq!(refusal(&harness, &damaged).0, "ACC_DIS_CURSOR_INVALID");
}

#[test]
fn dis_1_7a_without_a_confirmed_record_no_match_is_given() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let refused = refusal(&harness, &json!({"text": "energy"}));
    assert_eq!(refused.0, "ACC_AUD_UNAVAILABLE");
}

#[test]
fn ops_7_a_search_takes_no_thread_that_serves_other_requests() {
    let harness = Harness::new();
    search(&harness, &json!({"text": "energy"})).unwrap();
    let threads = harness.discover.catalogs.searched_on.lock().unwrap();
    // The runtime of the test serves every request on the thread of the test.
    assert_eq!(threads.len(), 1);
    assert_ne!(threads[0], std::thread::current().id());
}
