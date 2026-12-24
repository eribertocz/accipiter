//! The functions over the catalog of a user, with test implementations of the interfaces: the
//! order of their checks, their records, and what they read (DIS-1.7a, DIS-1.8, DIS-3.1c,
//! DIS-8.3).

#![cfg(test)]

mod query_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::discover::{CombinableBody, DiscoverBody, DiscoverRejection, ElementBody};
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::stage_one::RequestSizeLimit;
use accipiter_contracts::{Nullable, SessionTicket};
use accipiter_core::{
    CatalogAsked, CatalogOperation, CatalogPage, CatalogPageRequest, CatalogReply, CatalogView,
    DiscoverFunction, DiscoverReceived, KnownVersions, PageLimit, QueryPath,
};
use accipiter_ports::{
    ActiveModelState, AuditEvent, CompileDiagnostic, CompileFailure, DescribeAnswer,
    DescribeFailure, DiscoverEnd, LimitRejection, ModelRegistryError, PublicationState, Status,
    StoreError,
};
use query_support::{Harness, SESSION_ID, identity, model};
use serde_json::{Value, json};

type Asked = Result<CatalogAsked, DiscoverRejection>;

fn received(path: &QueryPath) -> DiscoverReceived {
    let request_id = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
    path.received_discover(request_id, Door::Api, DiscoverFunction::new("getCatalog"))
}

fn asked(operation: CatalogOperation) -> CatalogAsked {
    CatalogAsked {
        operation,
        ticket: None,
        languages: None,
        body: None,
    }
}

fn page(cursor: Option<&str>, known: KnownVersions) -> CatalogOperation {
    CatalogOperation::Page(CatalogPageRequest {
        view: CatalogView::Full,
        limit: PageLimit::default(),
        cursor: cursor.map(str::to_owned),
        known,
    })
}

fn first_page() -> CatalogOperation {
    page(None, KnownVersions::These(Vec::new()))
}

/// The request whose body is `body`.
fn with_body<B: DiscoverBody>(body: &Value, operation: fn(B) -> CatalogOperation) -> CatalogAsked {
    let bytes = body.to_string().into_bytes();
    let (read, ticket, members) = B::read(&bytes, RequestSizeLimit::DEFAULT).unwrap();
    CatalogAsked {
        operation: operation(read),
        ticket,
        languages: None,
        body: Some(members),
    }
}

fn element(reference: &str) -> CatalogAsked {
    let body = json!({"kind": "metric", "reference": reference});
    with_body::<ElementBody>(&body, CatalogOperation::Element)
}

fn combinable(metrics: &[&str]) -> CatalogAsked {
    let body = json!({"metrics": metrics});
    with_body::<CombinableBody>(&body, CatalogOperation::Combinable)
}

fn ask(harness: &Harness, asked: &Asked) -> Result<CatalogReply, Box<ErrorDocument>> {
    let received = received(&harness.path);
    let identity = identity();
    let answer = harness.path.catalog(&received, &identity, asked);
    harness.runtime.block_on(answer)
}

fn reply(harness: &Harness, asked: CatalogAsked) -> CatalogReply {
    ask(harness, &Ok(asked)).unwrap()
}

/// The code and the location of the refusal of `asked`.
fn refusal(harness: &Harness, asked: &Asked) -> (String, Option<String>) {
    let document = ask(harness, asked).unwrap_err();
    (document.code.as_str().to_owned(), document.location)
}

fn ends(harness: &Harness) -> Vec<DiscoverEnd> {
    let events = harness.audit.events();
    let end = |event: &AuditEvent| match event {
        AuditEvent::DiscoverEnd(end) => (**end).clone(),
        other => panic!("only end records, not {other:?}"),
    };
    events.iter().map(end).collect()
}

fn invalid(location: &str) -> Asked {
    Err(DiscoverRejection::Invalid {
        location: location.to_owned(),
    })
}

/// The harness whose active model is `c`, active immediately after `a`.
fn with_previous() -> Harness {
    let harness = Harness::new();
    let previous = Some(model('a').version().clone());
    let active = model('c').with_previous(previous);
    *harness.models.0.lock().unwrap() = ActiveModelState::Active(active);
    harness
}

// Covers: behavior/discover/catalog.md#20
#[test]
fn dis_1_7_dis_1_7a_an_answer_with_content_and_one_without_have_one_end_record_each() {
    let harness = Harness::new();
    let CatalogReply::Page(CatalogPage::Page(first)) = reply(&harness, asked(first_page())) else {
        panic!("the first answer has content");
    };
    let known = KnownVersions::These(vec![first.catalog_version.as_str().to_owned()]);
    let second = reply(&harness, asked(page(None, known)));
    assert!(matches!(
        second,
        CatalogReply::Page(CatalogPage::NotModified { .. })
    ));
    let ends = ends(&harness);
    assert_eq!(ends.len(), 2);
    for end in ends {
        assert_eq!(end.context.purpose, Purpose::Discover);
        assert_eq!(end.action, "getCatalog");
        assert_eq!(end.status, Status::Ok);
        assert_eq!(end.model.as_ref(), Some(model('a').version()));
        assert!(end.sealed.is_none());
    }
}

#[test]
fn dis_1_7a_the_body_is_sealed() {
    let harness = Harness::new();
    let body = json!({"kind": "metric", "reference": "ENERGY", "session": "ticket"});
    reply(
        &harness,
        with_body::<ElementBody>(&body, CatalogOperation::Element),
    );
    let end = ends(&harness).remove(0);
    let sealed = end.sealed.unwrap().document();
    assert_eq!(
        sealed["request"],
        json!({"kind": "metric", "reference": "ENERGY"})
    );
}

// Covers: behavior/discover/catalog.md#21
#[test]
fn dis_1_7a_without_a_confirmed_record_no_catalog_is_given() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let refused = refusal(&harness, &Ok(asked(first_page())));
    assert_eq!(refused.0, "ACC_AUD_UNAVAILABLE");
}

#[test]
fn dis_2_5_a_catalog_is_described_once_and_then_kept() {
    let harness = Harness::new();
    let first = reply(&harness, asked(first_page()));
    assert_eq!(reply(&harness, asked(first_page())), first);
    reply(&harness, element("ENERGY"));
    assert_eq!(harness.discover.describer.calls(), [('a', false)]);
    assert_eq!(harness.discover.catalogs.made.load(Ordering::SeqCst), 1);
}

// Covers: behavior/discover/catalog.md#8
#[test]
fn dis_2_6_a_session_gives_the_catalog_of_its_model_and_no_session_that_of_the_active_one() {
    let harness = Harness::new();
    let ticket = SessionTicket::try_from("ticket".to_owned()).unwrap();
    let in_session = CatalogAsked {
        ticket: Some(ticket),
        ..asked(first_page())
    };
    let versions = [in_session, asked(first_page())].map(|asked| match reply(&harness, asked) {
        CatalogReply::Page(CatalogPage::Page(page)) => page.model.as_str().to_owned(),
        other => panic!("a page, not {other:?}"),
    });
    assert_eq!(versions, ["b".repeat(64), "a".repeat(64)]);
    let sessions: Vec<_> = ends(&harness)
        .into_iter()
        .map(|end| end.context.session_id.map(|id| id.as_str().to_owned()))
        .collect();
    assert_eq!(sessions, [Some(SESSION_ID.to_owned()), None]);
}

#[test]
fn dis_10_2_the_languages_reach_every_function() {
    let harness = Harness::new();
    for asked in [
        asked(first_page()),
        element("ENERGY"),
        combinable(&["ENERGY"]),
    ] {
        let german = CatalogAsked {
            languages: Some("de".to_owned()),
            ..asked
        };
        let language = match reply(&harness, german) {
            CatalogReply::Page(CatalogPage::Page(page)) => page.language,
            CatalogReply::Element(answer) => answer.language,
            CatalogReply::Combinable(answer) => answer.language,
            other => panic!("an answer with a language, not {other:?}"),
        };
        assert_eq!(language.as_str(), "de");
    }
}

/// It is a help and no guarantee: nothing is compiled for it, so it says nothing of a request.
#[test]
fn dis_3_4_what_combines_compiles_nothing() {
    let harness = Harness::new();
    reply(&harness, combinable(&["ENERGY"]));
    assert!(harness.compiler.seen.lock().unwrap().is_empty());
}

/// Each request fails a check and every later one; the first answers.
#[test]
fn dis_3_1c_the_first_check_that_fails_answers() {
    let harness = Harness::with_publication(PublicationState::None);
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    let limit = &harness.limits.refusal;
    *limit.lock().unwrap() = Some(LimitRejection::Concurrency);
    let rejected = invalid("/kind");
    let cursor = Ok(asked(page(Some("damaged"), KnownVersions::Any)));
    assert_eq!(refusal(&harness, &rejected).0, "ACC_LIM_CONCURRENCY");
    *limit.lock().unwrap() = None;
    let expected = (
        "ACC_DIS_REQUEST_INVALID".to_owned(),
        Some("/kind".to_owned()),
    );
    assert_eq!(refusal(&harness, &rejected), expected);
    assert_eq!(refusal(&harness, &cursor).0, "ACC_REC_NO_ACTIVE_MODEL");
    *harness.models.0.lock().unwrap() = ActiveModelState::Active(model('a'));
    assert_eq!(refusal(&harness, &cursor).0, "ACC_REC_NO_DATA_PUBLICATION");
    assert_eq!(harness.discover.describer.calls(), []);
    harness.publication.adopt(query_support::publication());
    assert_eq!(refusal(&harness, &cursor).0, "ACC_DIS_CURSOR_INVALID");
    let released = harness.limits.released.load(Ordering::SeqCst);
    let refused = 1;
    assert_eq!(
        released + refused,
        harness.limits.admitted.load(Ordering::SeqCst)
    );
}

// Covers: behavior/discover/catalog.md#22
#[test]
fn dis_1_8_the_request_over_the_limit_per_minute_is_refused() {
    let harness = Harness::new();
    assert!(ask(&harness, &Ok(asked(first_page()))).is_ok());
    let rate = LimitRejection::Rate {
        retry_after_seconds: 3,
    };
    *harness.limits.refusal.lock().unwrap() = Some(rate);
    let described = harness.discover.describer.calls().len();
    assert_eq!(
        refusal(&harness, &Ok(asked(first_page()))).0,
        "ACC_LIM_RATE"
    );
    assert_eq!(harness.discover.describer.calls().len(), described);
}

#[test]
fn dis_3_1c_a_rejected_form_is_recorded_without_its_body() {
    let harness = Harness::new();
    refusal(&harness, &invalid("/reference"));
    let end = ends(&harness).remove(0);
    let code = "ACC_DIS_REQUEST_INVALID".into();
    assert_eq!(end.status, Status::Error { code });
    assert!(end.sealed.is_none() && end.model.is_none());
}

// Covers: behavior/discover/catalog.md#23
#[test]
fn dis_1_8_without_an_active_model_no_function_answers() {
    let harness = Harness::new();
    *harness.models.0.lock().unwrap() = ActiveModelState::None;
    let functions = [
        asked(first_page()),
        element("ENERGY"),
        combinable(&["ENERGY"]),
        asked(CatalogOperation::Changes),
    ];
    for asked in functions {
        assert_eq!(refusal(&harness, &Ok(asked)).0, "ACC_REC_NO_ACTIVE_MODEL");
    }
}

// Covers: behavior/discover/catalog.md#27
#[test]
fn dis_1_8_without_an_adopted_publication_no_function_answers() {
    for harness in [Harness::with_publication(PublicationState::None), {
        let harness = with_previous();
        *harness.publication.state.lock().unwrap() = PublicationState::None;
        harness
    }] {
        let functions = [
            asked(first_page()),
            element("ENERGY"),
            combinable(&["ENERGY"]),
            asked(CatalogOperation::Changes),
        ];
        for asked in functions {
            let refused = refusal(&harness, &Ok(asked));
            assert_eq!(refused.0, "ACC_REC_NO_DATA_PUBLICATION");
        }
        assert_eq!(harness.discover.describer.calls(), []);
    }
}

// Covers: behavior/discover/catalog.md#25
#[test]
fn dis_1_3a_an_unauthorized_reference_and_a_nonexistent_one_are_the_same() {
    // Neither is in the catalog of the user: the double, as `describe`, does not know why.
    let run = |asked: CatalogAsked| {
        let harness = Harness::new();
        let mut answer = ask(&harness, &Ok(asked)).unwrap_err();
        assert_eq!(
            answer.request_id,
            ends(&harness)[0].context.request_id.into()
        );
        answer.request_id = identity_of_zero();
        let mut end = ends(&harness).remove(0);
        assert!(end.sealed.take().is_some());
        let calls = (
            harness.discover.describer.calls(),
            harness.discover.catalogs.made.load(Ordering::SeqCst),
            harness.discover.catalogs.lookups.load(Ordering::SeqCst),
            harness.limits.admitted.load(Ordering::SeqCst),
        );
        (answer, format!("{end:?}"), calls)
    };
    assert_eq!(run(element("HIDDEN")), run(element("ABSENT")));
    let (one, other) = (["ENERGY", "HIDDEN"], ["ENERGY", "ABSENT"]);
    assert_eq!(run(combinable(&one)), run(combinable(&other)));
    let harness = Harness::new();
    let not_found = "ACC_DIS_NOT_FOUND".to_owned();
    assert_eq!(
        refusal(&harness, &Ok(element("HIDDEN"))),
        (not_found.clone(), None)
    );
    let place = Some("/metrics/1".to_owned());
    assert_eq!(refusal(&harness, &Ok(combinable(&one))), (not_found, place));
}

fn identity_of_zero() -> accipiter_contracts::Uuid {
    "00000000-0000-0000-0000-000000000000"
        .to_owned()
        .try_into()
        .unwrap()
}

fn not_admitted() -> DescribeFailure {
    DescribeFailure::Compiler(CompileFailure::Rejected {
        diagnostics: vec![CompileDiagnostic {
            code: "RSEC-01".to_owned(),
            message: "The security context is not admitted.".to_owned(),
            location: None,
        }],
        warnings: vec!["WMOD-01".to_owned()],
    })
}

#[test]
fn dis_1_8_a_context_not_admitted_answers_what_a_query_gets() {
    let harness = Harness::new();
    harness.discover.describer.answer('a', Err(not_admitted()));
    let document = ask(&harness, &Ok(asked(first_page()))).unwrap_err();
    assert_eq!(document.code.as_str(), "RSEC-01");
    assert_eq!(document.diagnostics.unwrap().len(), 1);
    assert_eq!(ends(&harness)[0].warnings, ["WMOD-01"], "REC-6.6");
    assert_eq!(harness.discover.catalogs.made.load(Ordering::SeqCst), 0);
    for (answer, code) in [
        (Ok(DescribeAnswer::Unreadable), ErrorCode::Internal),
        (
            Err(DescribeFailure::Compiler(CompileFailure::Internal)),
            ErrorCode::Internal,
        ),
        (
            Err(DescribeFailure::Registry(ModelRegistryError::Storage(
                StoreError::Unavailable,
            ))),
            ModelRegistryError::Storage(StoreError::Unavailable).code(),
        ),
    ] {
        harness.discover.describer.answer('a', answer);
        assert_eq!(refusal(&harness, &Ok(asked(first_page()))).0, code.text());
    }
}

fn news(harness: &Harness, asked: CatalogAsked) -> (String, Nullable<String>, usize) {
    match reply(harness, asked) {
        CatalogReply::Changes(answer) => {
            let previous = match answer.previous_model {
                Nullable::Null => Nullable::Null,
                Nullable::Value(version) => Nullable::Value(version.as_str().to_owned()),
            };
            (
                answer.model.as_str().to_owned(),
                previous,
                answer.changes.len(),
            )
        }
        other => panic!("the news, not {other:?}"),
    }
}

#[test]
fn dis_8_2_dis_8_3a_the_active_model_is_compared_with_the_one_before_it_whatever_the_session() {
    let harness = with_previous();
    let ticket = SessionTicket::try_from("ticket".to_owned()).unwrap();
    let in_session = CatalogAsked {
        ticket: Some(ticket),
        ..asked(CatalogOperation::Changes)
    };
    let expected = ("c".repeat(64), Nullable::Value("a".repeat(64)), 1);
    assert_eq!(news(&harness, in_session), expected);
    assert_eq!(
        harness.discover.describer.calls(),
        [('c', false), ('a', true)]
    );
    let compared = harness.discover.catalogs.compared.lock().unwrap().clone();
    assert_eq!(compared, [("a".to_owned(), "c".to_owned())]);
    assert!(harness.sessions.pins.lock().unwrap().is_empty());
}

// Covers: behavior/discover/values-and-freshness.md#14
#[test]
fn dis_8_3b_without_a_previous_model_that_can_be_read_there_are_no_changes() {
    let nothing = |digit: &str| (digit.repeat(64), Nullable::Null, 0);
    let changes = || asked(CatalogOperation::Changes);
    assert_eq!(news(&Harness::new(), changes()), nothing("a"));
    let harness = with_previous();
    for answer in [Ok(DescribeAnswer::Unreadable), Err(not_admitted())] {
        harness.discover.describer.answer('a', answer);
        assert_eq!(news(&harness, changes()), nothing("c"));
    }
    let unavailable =
        DescribeFailure::Registry(ModelRegistryError::Storage(StoreError::Unavailable));
    harness.discover.describer.answer('a', Err(unavailable));
    let refused = refusal(&harness, &Ok(changes()));
    assert_eq!(
        refused.0,
        ModelRegistryError::Storage(StoreError::Unavailable)
            .code()
            .text()
    );
    harness.discover.describer.answer('c', Err(not_admitted()));
    assert_eq!(refusal(&harness, &Ok(changes())).0, "RSEC-01");
}

#[test]
fn dis_2_5_64_requests_at_once_get_the_answers_of_one_at_a_time() {
    let functions = [
        asked(first_page()),
        element("ENERGY"),
        combinable(&["ENERGY"]),
        asked(CatalogOperation::Changes),
    ];
    let functions: Vec<Asked> = functions.into_iter().map(Ok).collect();
    let alone: Vec<CatalogReply> = functions
        .iter()
        .map(|asked| ask(&with_previous(), asked).unwrap())
        .collect();
    let harness = with_previous();
    let (path, functions) = (Arc::new(harness.path), Arc::new(functions));
    let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    runtime.block_on(async {
        let requests: Vec<_> = (0..64_usize)
            .map(|number| {
                let (path, functions) = (Arc::clone(&path), Arc::clone(&functions));
                tokio::spawn(async move {
                    let received = received(&path);
                    let asked = &functions[number % 4];
                    path.catalog(&received, &identity(), asked).await
                })
            })
            .collect();
        for (number, request) in requests.into_iter().enumerate() {
            assert_eq!(request.await.unwrap().unwrap(), alone[number % 4]);
        }
    });
    assert_eq!(harness.audit.events().len(), 64);
}
