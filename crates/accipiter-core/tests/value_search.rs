//! The search by value through the whole request path, with test implementations of the
//! interfaces: its lists, its cost, its records and its receipts (DIS-9, DIS-1.7a).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::{ErrorCode, ExecutionCode};
use accipiter_contracts::common::Door;
use accipiter_contracts::discover::ValueSearchAnswer;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_core::{DiscoverChecked, DiscoverFunction, DiscoverReceived};
use accipiter_ports::{
    ActiveModelState, AuditEvent, CancelledBy, ExecutionFailure, LimitRejection, PublicationState,
    SearchedField, Status,
};
use query_support::value_search::{DISTINCT_MAX, read};
use query_support::{
    Behavior, Harness, MANIFEST, MATCHES_MAX, NEWER_MANIFEST, PINNED_MANIFEST, SESSION_ID,
    identity, model, publication_of, table,
};
use serde_json::{Map, Value, json};

const ACTION: &str = "searchValues";
const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";
/// A text of the user, which only a sealed part may hold.
const TEXT: &str = "north-6620";

type Outcome = Result<ValueSearchAnswer, Box<ErrorDocument>>;

fn received(harness: &Harness) -> DiscoverReceived {
    let request_id = harness.path.first_stages().start().unwrap();
    let function = DiscoverFunction::new(ACTION);
    harness
        .path
        .received_discover(request_id, Door::Api, function)
}

fn body(text: &str) -> Map<String, Value> {
    let body = json!({ "text": text, "session": TICKET });
    body.as_object().unwrap().clone()
}

/// The identifier of a search for `text` and its outcome, with `ticket`.
fn search_with(
    harness: &Harness,
    text: &str,
    ticket: Option<&SessionTicket>,
) -> (RequestId, Outcome) {
    let received = received(harness);
    let (caller, body) = (identity(), body(text));
    let searching = harness
        .path
        .search_values(&received, &caller, Some(&body), |searches| {
            Ok(DiscoverChecked {
                request: searches.text(text)?,
                ticket: ticket.cloned(),
            })
        });
    let outcome = harness.runtime.block_on(searching);
    harness.settle();
    let events = format!("{:?}", harness.audit.events());
    assert!(!events.contains(TEXT), "no text of the user in the clear");
    (received.request_id(), outcome)
}

fn search(harness: &Harness) -> Outcome {
    search_with(harness, TEXT, None).1
}

/// A harness whose searches read `fields`, whose lists the executor answers in order.
fn harness(fields: &[(&str, &[Option<&'static str>])]) -> Harness {
    let harness = Harness::new();
    let lists = fields.iter().map(|(reference, _)| read(reference));
    let searches = &harness.discover.value_searches;
    searches.cover(lists.collect());
    let texts = fields
        .iter()
        .map(|(_, texts)| Behavior::Texts(texts.to_vec()));
    harness.executor.sequence.lock().unwrap().extend(texts);
    harness
}

/// The matches, each with its field and its value.
fn matches(answer: &ValueSearchAnswer) -> Vec<(&str, &str)> {
    let matches = answer.matches.iter();
    matches
        .map(|found| (found.field.as_str(), found.value.as_str()))
        .collect()
}

/// The records, by their kind and the end of each: a `discover` record, a start or an end.
fn kinds(harness: &Harness) -> Vec<&'static str> {
    let events = harness.audit.events();
    let kind = |event: &AuditEvent| match event {
        AuditEvent::DiscoverEnd(_) => "search",
        AuditEvent::RequestStart(_) => "start",
        AuditEvent::RequestEnd(_) => "end",
        other => panic!("not {other:?}"),
    };
    events.iter().map(kind).collect()
}

fn code(outcome: &Outcome) -> &str {
    outcome.as_ref().unwrap_err().code.as_str()
}

const NORTH: &str = "the north-6620 zone";

// Covers: behavior/discover/search.md#4
#[test]
fn dis_9_5_a_match_states_its_field_its_dataset_and_the_request_that_accredits_it() {
    let harness = harness(&[
        ("ZONES.NAME", &[Some("south"), Some(NORTH), None]),
        ("CITIES.NAME", &[Some("south")]),
    ]);
    let answer = search(&harness).unwrap();
    assert_eq!(matches(&answer), [("ZONES.NAME", NORTH)]);
    assert_eq!(answer.matches[0].dataset, "ZONES");
    assert!(!answer.may_have_more);
    assert_eq!(answer.excluded_fields, [""; 0]);
    let request_id = answer.matches[0].request_id.as_str();
    let request_id = RequestId::parse(request_id).unwrap();
    let (caller, reading) = (identity(), harness.path.first_stages().start().unwrap());
    let requested = request_id.to_string();
    let kept = harness.path.kept_receipt(reading, &caller, &requested);
    assert!(harness.runtime.block_on(kept).is_ok());
}

// Covers: behavior/discover/search.md#11
#[test]
fn dis_1_7a_the_search_has_its_record_with_the_text_sealed_and_each_list_its_own() {
    let harness = harness(&[("ZONES.NAME", &[Some(NORTH)]), ("CITIES.NAME", &[])]);
    let (request_id, outcome) = search_with(&harness, TEXT, None);
    outcome.unwrap();
    assert_eq!(kinds(&harness), ["start", "end", "start", "end", "search"]);
    let mut lists = Vec::new();
    for event in harness.audit.events() {
        match event {
            AuditEvent::DiscoverEnd(end) => {
                assert_eq!(end.context.request_id, request_id);
                assert_eq!((end.action, end.status), (ACTION, Status::Ok));
                assert_eq!(end.model.as_ref(), Some(model('a').version()));
                let sealed = end.sealed.unwrap().document();
                assert_eq!(sealed["request"], json!({ "text": TEXT }));
            }
            AuditEvent::RequestStart(start) => {
                assert_eq!(start.context.purpose, Purpose::Discover);
                assert_eq!(start.context.action, Some(ACTION));
                let sealed = start.sealed.unwrap().document();
                assert!(!sealed.to_string().contains(TEXT), "{sealed}");
                lists.push((start.context.request_id, sealed["request"]["query"].clone()));
            }
            _ => {}
        }
    }
    assert_ne!(lists[0].0, lists[1].0);
    assert_ne!(lists[0].0, request_id);
    let questions: Vec<_> = lists.into_iter().map(|(_, question)| question).collect();
    let question = |field: &str| json!({ "dimensions": [field] });
    assert_eq!(questions, [question("ZONES.NAME"), question("CITIES.NAME")]);
}

// Covers: behavior/discover/search.md#17
#[test]
fn dis_1_7a_without_a_field_there_are_no_matches_and_one_record() {
    let harness = harness(&[]);
    let expected = ValueSearchAnswer {
        matches: Vec::new(),
        may_have_more: false,
        excluded_fields: Vec::new(),
    };
    assert_eq!(search(&harness), Ok(expected));
    assert_eq!(kinds(&harness), ["search"]);
    assert_eq!(*harness.limits.lists.lock().unwrap(), [0]);
}

#[test]
fn dis_9_1a_the_lists_are_taken_from_the_limit_in_one_step_and_under_one_turn() {
    let harness = harness(&[("A.B", &[]), ("C.D", &[])]);
    let mut covered = harness.discover.value_searches.covered.lock().unwrap();
    covered.cost = 5;
    drop(covered);
    search(&harness).unwrap();
    assert_eq!(*harness.limits.lists.lock().unwrap(), [5]);
    assert_eq!(harness.limits.admitted.load(Ordering::SeqCst), 1);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

// Covers: behavior/discover/search.md#15
#[test]
fn dis_9_1a_lists_that_do_not_all_fit_are_not_read_and_leave_one_record() {
    let harness = harness(&[("A.B", &[]), ("C.D", &[])]);
    *harness.limits.lists_refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 17,
    });
    let outcome = search(&harness);
    assert_eq!(code(&outcome), "ACC_LIM_RATE");
    assert_eq!(outcome.unwrap_err().retry_after_seconds, Some(17));
    assert_eq!(harness.executor.executions(), 0);
    assert_eq!(kinds(&harness), ["search"]);
}

// Covers: behavior/discover/search.md#22
#[test]
fn dis_9_3_the_null_is_not_counted_and_one_value_more_than_the_maximum_excludes() {
    let full = [Some("n1"), Some("n2"), Some("n3"), Some(NORTH), None];
    let over = [Some("n1"), Some("n2"), Some("n3"), Some("n4"), Some(NORTH)];
    let harness = harness(&[("FULL.NAME", &full), ("OVER.NAME", &over)]);
    let answer = search(&harness).unwrap();
    assert_eq!(matches(&answer), [("FULL.NAME", NORTH)]);
    assert_eq!(answer.excluded_fields, ["OVER.NAME"]);
    let sizes = harness.discover.value_searches.sizes.lock().unwrap();
    let values_of = |field: &str, size| (field.to_owned(), size);
    let expected = [
        values_of("FULL.NAME", DISTINCT_MAX),
        values_of("OVER.NAME", DISTINCT_MAX + 1),
    ];
    assert_eq!(*sizes, expected);
}

#[test]
fn dis_9_3_a_field_known_to_be_too_large_is_excluded_and_not_read() {
    let harness = harness(&[("ZONES.NAME", &[Some(NORTH)])]);
    let reference = "CITIES.NAME".to_owned();
    let mut covered = harness.discover.value_searches.covered.lock().unwrap();
    covered
        .fields
        .insert(0, SearchedField::TooLarge { reference });
    drop(covered);
    let answer = search(&harness).unwrap();
    assert_eq!(matches(&answer), [("ZONES.NAME", NORTH)]);
    assert_eq!(answer.excluded_fields, ["CITIES.NAME"]);
    assert_eq!(harness.executor.executions(), 1);
}

fn too_many_rows() -> Behavior {
    let failure = ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded);
    Behavior::Fail(Vec::new(), failure)
}

#[test]
fn dis_9_4a_a_list_with_more_rows_than_its_lane_allows_is_excluded_for_this_answer() {
    let harness = harness(&[("ZONES.NAME", &[]), ("CITIES.NAME", &[])]);
    let lists = [too_many_rows(), Behavior::Texts(vec![Some(NORTH)])];
    *harness.executor.sequence.lock().unwrap() = lists.into();
    let answer = search(&harness).unwrap();
    assert_eq!(matches(&answer), [("CITIES.NAME", NORTH)]);
    assert_eq!(answer.excluded_fields, ["ZONES.NAME"]);
    let sizes = harness.discover.value_searches.sizes.lock().unwrap();
    assert_eq!(sizes.len(), 1, "its size is not known");
}

#[test]
fn dis_9_4b_the_first_matches_are_delivered_and_every_list_is_read() {
    let two = [Some("north-6620 a"), Some("north-6620 b")];
    for (fields, may_have_more) in [(1, false), (2, true), (4, true)] {
        let names = ["A.X", "B.X", "C.X", "D.X"].into_iter().take(fields);
        let lists: Vec<_> = names.map(|name| (name, two.as_slice())).collect();
        let harness = harness(&lists);
        let answer = search(&harness).unwrap();
        assert_eq!(answer.may_have_more, may_have_more, "{fields} fields");
        let all: Vec<_> = lists
            .iter()
            .flat_map(|(name, texts)| texts.iter().flatten().map(|text| (*name, *text)))
            .take(MATCHES_MAX as usize)
            .collect();
        assert_eq!(matches(&answer), all);
        assert_eq!(harness.executor.executions(), fields);
    }
}

#[test]
fn dis_9_4a_a_list_that_fails_gives_its_error_to_the_whole_search() {
    let harness = harness(&[("ZONES.NAME", &[]), ("CITIES.NAME", &[])]);
    let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    let lists = [
        Behavior::Texts(vec![Some(NORTH)]),
        Behavior::Fail(Vec::new(), failure),
    ];
    *harness.executor.sequence.lock().unwrap() = lists.into();
    let (request_id, outcome) = search_with(&harness, TEXT, None);
    assert_eq!(code(&outcome), ExecutionCode::TimeLimitExceeded.text());
    let answered = outcome.unwrap_err().request_id;
    assert_eq!(answered.as_str(), request_id.to_string());
    assert_eq!(kinds(&harness), ["start", "end", "start", "end", "search"]);
}

#[test]
fn dis_9_4a_every_list_is_over_the_publication_of_the_search_and_none_is_retried() {
    let expired = ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired);
    let harness = harness(&[("ZONES.NAME", &[]), ("CITIES.NAME", &[])]);
    let lists = [
        Behavior::Texts(Vec::new()),
        Behavior::Fail(Vec::new(), expired),
    ];
    *harness.executor.sequence.lock().unwrap() = lists.into();
    let tables = vec![table("orders", Some("t-9"))];
    let newer = publication_of(NEWER_MANIFEST, tables);
    harness.publication.adopt_after_next_read(newer);
    assert_eq!(code(&search(&harness)), "ACC_EXD_VERSION_EXPIRED");
    let manifests = harness.executor.manifests.lock().unwrap();
    assert_eq!(*manifests, [MANIFEST, MANIFEST]);
}

#[test]
fn dis_9_2a_a_ticket_pins_what_the_fields_are_checked_against_and_read_over() {
    let harness = harness(&[("ZONES.NAME", &[Some(NORTH)])]);
    let ticket = SessionTicket::try_from(TICKET.to_owned()).unwrap();
    search_with(&harness, TEXT, Some(&ticket)).1.unwrap();
    let scopes = harness.discover.value_searches.scopes.lock().unwrap();
    let pinned = (model('b').version().as_str().to_owned(), PINNED_MANIFEST);
    assert_eq!(*scopes, [(pinned.0, pinned.1.to_owned())]);
    let manifests = harness.executor.manifests.lock().unwrap();
    assert_eq!(*manifests, [PINNED_MANIFEST]);
    for event in harness.audit.events() {
        let context = match &event {
            AuditEvent::RequestStart(start) => &start.context,
            AuditEvent::RequestEnd(end) => &end.context,
            AuditEvent::DiscoverEnd(end) => &end.context,
            other => panic!("not {other:?}"),
        };
        assert_eq!(context.session_id.as_ref().unwrap().as_str(), SESSION_ID);
    }
}

#[test]
fn dis_3_1c_the_limits_come_before_the_text_and_the_text_before_the_model() {
    let harness = harness(&[]);
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    let short = || search_with(&harness, "-", None).1;
    let invalid = short();
    assert_eq!(code(&invalid), "ACC_DIS_REQUEST_INVALID");
    let location = invalid.unwrap_err().location;
    assert_eq!(location.as_deref(), Some("/text"));
    assert_eq!(code(&search(&harness)), "ACC_REC_NO_ACTIVE_MODEL");
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 17,
    });
    assert_eq!(code(&short()), "ACC_LIM_RATE");
    assert_eq!(harness.discover.describer.calls(), []);
}

#[test]
fn dis_1_8_without_a_publication_nothing_is_searched() {
    let harness = Harness::with_publication(PublicationState::None);
    let outcome = search(&harness);
    assert_eq!(code(&outcome), "ACC_REC_NO_DATA_PUBLICATION");
}

#[test]
fn rec_11_2_a_list_whose_start_or_end_is_not_recorded_gives_no_match() {
    let harness = harness(&[("ZONES.NAME", &[Some(NORTH)])]);
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(code(&search(&harness)), "ACC_AUD_UNAVAILABLE");
    assert_eq!(harness.executor.executions(), 0);
    harness.audit.unavailable.store(false, Ordering::SeqCst);
    let at_end = &harness.audit.unavailable_at_end;
    at_end.store(true, Ordering::SeqCst);
    assert_eq!(code(&search(&harness)), "ACC_AUD_UNAVAILABLE");
}

#[test]
fn rec_12_1_a_search_its_client_leaves_stops_its_list_and_both_are_recorded() {
    let harness = harness(&[("ZONES.NAME", &[]), ("CITIES.NAME", &[])]);
    let lists = [Behavior::UntilCancelled].into();
    *harness.executor.sequence.lock().unwrap() = lists;
    let received = received(&harness);
    let caller = identity();
    let searching = harness
        .path
        .search_values(&received, &caller, None, |searches| {
            Ok(DiscoverChecked {
                request: searches.text(TEXT)?,
                ticket: None,
            })
        });
    harness.runtime.block_on(async {
        let left = tokio::time::timeout(Duration::from_millis(200), searching).await;
        assert!(left.is_err());
        while harness.audit.events().len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    harness.settle();
    assert!(harness.executor.cancelled.load(Ordering::SeqCst));
    assert_eq!(harness.executor.executions(), 1);
    let cancelled = Status::Cancelled {
        code: "ACC_REC_CANCELLED".into(),
        by: CancelledBy::Client,
    };
    let events = harness.audit.events();
    let ended = events.iter().filter_map(|event| match event {
        AuditEvent::DiscoverEnd(end) => Some(&end.status),
        AuditEvent::RequestEnd(end) => Some(&end.status),
        _ => None,
    });
    assert_eq!(ended.collect::<Vec<_>>(), [&cancelled, &cancelled]);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn dis_9_5_a_list_that_is_not_of_texts_ends_the_search() {
    let harness = harness(&[("sales.region", &[])]);
    let numbers = Behavior::Rows(vec![vec![1]]);
    *harness.executor.sequence.lock().unwrap() = [numbers].into();
    assert_eq!(code(&search(&harness)), "ACC_INTERNAL");
}
