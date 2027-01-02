//! The one record of a request to a discover function that executes no query (AUD-2.1a, AUD-3.2).

#![cfg(test)]

mod common;

use std::borrow::Cow;
use std::collections::BTreeMap;

use accipiter_audit::{AuditEvent, GroupCommit, SealedContent, SecurityContext, Status};
use accipiter_contracts::documents::audit_record::{AuditRecord, Purpose};
use accipiter_ports::{
    Asked, AuditRead, DiscoverEnd, Form, ModelVersion, ReadAction, RecordedIdentity, RequestEnd,
    RequestStart,
};
use common::{block_on, check_chain, context, group_records, identity, open_sealed, period_key};
use serde_json::{Map, Value, json};

/// A searched text, which only the sealed part may hold.
const SEARCHED: &str = "searched-text-6620";

fn sealed_body() -> SealedContent {
    let body = json!({"text": SEARCHED, "session": "ticket.never-stored.sig"});
    let body = body.as_object().unwrap().clone();
    SealedContent::of_body(body, SecurityContext::of(&identity()))
}

fn explanation() -> AuditEvent {
    let context = context(1);
    AuditEvent::AuditRead(AuditRead {
        request_id: context.request_id,
        door: context.door,
        identity: RecordedIdentity::from(&identity()),
        action: ReadAction::Explain,
        filter: Map::new(),
        sealed: Some(sealed_body()),
    })
}

fn event(sealed: bool, status: Status) -> AuditEvent {
    let mut context = context(1);
    context.purpose = Purpose::Discover;
    AuditEvent::DiscoverEnd(Box::new(DiscoverEnd {
        context,
        action: "searchCatalog",
        model: ModelVersion::new(&"a".repeat(64)),
        sealed: sealed.then(sealed_body),
        status,
        timings_ms: BTreeMap::from([("limit".to_owned(), 2)]),
        warnings: Vec::new(),
    }))
}

/// The one record of `kind` in `records`.
fn record_of(kind: &str, records: &[Map<String, Value>]) -> Map<String, Value> {
    let mut found = records.iter().filter(|record| record["kind"] == kind);
    let record = found.next().unwrap().clone();
    assert!(found.next().is_none(), "one record");
    record
}

#[test]
fn aud_2_1a_the_end_record_names_the_function_and_the_pinned_model() {
    let (store, log) = common::new_log();
    block_on(log.record(&event(false, Status::Ok))).unwrap();
    let record = record_of("request", &check_chain(&store, &log));
    assert_eq!(record["phase"], "end");
    assert_eq!(record["purpose"], "discover");
    assert_eq!(record["asked"], json!({"action": "searchCatalog"}));
    assert_eq!(record["pinned"], json!({"model": "a".repeat(64)}));
    assert_eq!(record["outcome"], json!({"status": "ok"}));
    assert_eq!(record["timings_ms"], json!({"limit": 2}));
    assert!(!record.contains_key("warnings"));
}

#[test]
fn rec_6_6_the_end_record_holds_the_warnings_of_a_rejected_question() {
    let (store, log) = common::new_log();
    let code = "EQRY-07".into();
    let mut event = event(false, Status::Error { code });
    let AuditEvent::DiscoverEnd(end) = &mut event else {
        unreachable!("it is an end record");
    };
    end.warnings = vec!["WMOD-01".to_owned(), "WQRY-02".to_owned()];
    block_on(log.record(&event)).unwrap();
    let record = record_of("request", &check_chain(&store, &log));
    assert_eq!(record["warnings"], json!(["WMOD-01", "WQRY-02"]));
}

#[test]
fn dis_1_7a_both_records_of_a_query_of_a_discover_function_name_it() {
    let (store, log) = common::new_log();
    let mut context = context(1);
    context.purpose = Purpose::Discover;
    context.action = Some("fieldValues");
    let start = AuditEvent::RequestStart(Box::new(RequestStart {
        context: context.clone(),
        pinned: None,
        asked: Some(Asked {
            metrics: Vec::new(),
            dimensions: vec!["ZONES.NAME".to_owned()],
            filters: Vec::new(),
            form: Form::Query,
            target: None,
        }),
        plan: None,
        sealed: None,
    }));
    let end = AuditEvent::RequestEnd(RequestEnd {
        context,
        status: Status::Ok,
        result: None,
        timings_ms: BTreeMap::new(),
        warnings: Vec::new(),
    });
    block_on(log.record(&start)).unwrap();
    block_on(log.record(&end)).unwrap();
    let records = check_chain(&store, &log);
    let asked: Vec<&Value> = records
        .iter()
        .filter(|record| record["kind"] == "request")
        .map(|record| &record["asked"])
        .collect();
    assert_eq!(
        asked,
        [
            &json!({"metrics": [], "dimensions": ["ZONES.NAME"], "filters": [], "form": "query",
                    "action": "fieldValues"}),
            &json!({"action": "fieldValues"}),
        ]
    );
}

/// Writes `event` and gives its record of `kind`, whose sealed part holds the body without its
/// ticket, and whose clear part holds nothing of it.
fn sealed_record(event: &AuditEvent, kind: &str) -> Map<String, Value> {
    let bench = common::bench(GroupCommit::new(0, 256, 2_000).unwrap());
    block_on(bench.log.record(event)).unwrap();
    let stored: Vec<_> = bench.store.stored().into_iter().map(|(_, b)| b).collect();
    let records: Vec<_> = stored
        .iter()
        .flat_map(|bytes| group_records(bytes))
        .collect();
    let mut record = record_of(kind, &records);
    let key = period_key(&bench.store, "2026-11-28");
    let name = format!("{}:{}", bench.log.chain_id(), record["seq"]);
    let clear = open_sealed(&key, &record, &name).unwrap();
    assert_eq!(clear["request"], json!({"text": SEARCHED}), "no ticket");
    assert_eq!(clear["security_context"]["subject"], "company:u-123");
    let read = accipiter_contracts::read_value::<AuditRecord>(&Value::Object(record.clone()));
    assert!(read.is_ok(), "the record is of the contract");
    record.remove("sealed");
    assert!(!Value::Object(record.clone()).to_string().contains(SEARCHED));
    record
}

#[test]
fn aud_3_2_the_body_is_only_in_the_sealed_part_of_the_end_record() {
    let code = Cow::Borrowed("ACC_LIM_CONCURRENCY");
    let record = sealed_record(&event(true, Status::Error { code }), "request");
    assert_eq!(record["outcome"]["code"], "ACC_LIM_CONCURRENCY");
}

#[test]
fn aud_2_4_the_question_of_an_explanation_is_only_in_the_sealed_part_of_its_record() {
    let record = sealed_record(&explanation(), "audit_read");
    assert_eq!(record["asked"], json!({"action": "explain", "filter": {}}));
}

#[test]
fn job_3_3_the_record_of_a_collection_says_its_job() {
    const JOB: &str = "01890a5d-ac96-774b-bcce-b302099a8057";
    let (store, log) = common::new_log();
    for target in [None, Some(JOB.to_owned())] {
        block_on(log.record(&AuditEvent::RequestStart(Box::new(RequestStart {
            context: context(1),
            pinned: None,
            asked: Some(Asked {
                metrics: vec!["energy".to_owned()],
                dimensions: Vec::new(),
                filters: Vec::new(),
                form: Form::Query,
                target,
            }),
            plan: None,
            sealed: None,
        }))))
        .unwrap();
    }
    let records = check_chain(&store, &log);
    assert_eq!(records[1]["asked"].get("target"), None);
    assert_eq!(records[2]["asked"]["target"], JOB);
}
