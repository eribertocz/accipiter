//! Reading the audit log through the core: the `audit_read` record first, then the read; "my
//! queries" reads only the caller's queries; nothing is read when the record is not confirmed
//! (AUD-2.4, AUD-8.2).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::common::Door;
use accipiter_core::{
    AuditCaller, AuditRange, AuditReadAnswer, AuditReadError, AuditReadRequest, PageLimit,
    PageRequest, SearchFilter, SearchRequest, UsageDays, UtcDay,
};
use accipiter_ports::{AuditEvent, ReadAction, RecordedIdentity, UtcTimestamp};
use query_support::{Asked, Harness, identity};
use serde_json::json;

fn range() -> AuditRange {
    AuditRange::new(
        UtcTimestamp::from_unix_nanoseconds(0),
        UtcTimestamp::from_unix_nanoseconds(86_400_000_000_000),
    )
    .unwrap()
}

fn page() -> PageRequest {
    PageRequest {
        range: range(),
        limit: PageLimit::default(),
        cursor: Some("cursor".to_owned()),
    }
}

fn read(harness: &Harness, request: AuditReadRequest) -> Result<AuditReadAnswer, AuditReadError> {
    let caller = identity();
    let request_id = harness.path.first_stages().start().unwrap();
    harness.runtime.block_on(harness.path.read_audit(
        AuditCaller {
            request_id,
            door: Door::Api,
            identity: &caller,
        },
        request,
    ))
}

/// One request of each read.
fn every_read() -> [AuditReadRequest; 4] {
    [
        AuditReadRequest::Search(SearchRequest {
            filter: SearchFilter::default(),
            page: page(),
        }),
        AuditReadRequest::Mine(page()),
        AuditReadRequest::Usage(
            UsageDays::new(UtcDay::from_days(0), UtcDay::from_days(1)).unwrap(),
        ),
        AuditReadRequest::Verify(range()),
    ]
}

#[test]
fn aud_2_4_every_read_is_recorded_before_it_is_read() {
    let harness = Harness::new();
    for request in every_read() {
        read(&harness, request).unwrap();
    }
    let events = harness.audit.events();
    let actions: Vec<ReadAction> = events
        .iter()
        .map(|event| match event {
            AuditEvent::AuditRead(read) => {
                assert_eq!(read.identity, RecordedIdentity::from(&identity()));
                assert_eq!(read.door, Door::Api);
                assert!(!read.filter.contains_key("cursor"));
                read.action
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        actions,
        [
            ReadAction::SearchAudit,
            ReadAction::MyQueries,
            ReadAction::Usage,
            ReadAction::VerifyAudit
        ]
    );
    let recorded_before: Vec<usize> = harness
        .reader
        .reads()
        .iter()
        .map(|(_, count)| *count)
        .collect();
    assert_eq!(recorded_before, [1, 2, 3, 4]);
    let AuditEvent::AuditRead(usage) = &events[2] else {
        panic!("an audit_read record");
    };
    assert_eq!(
        serde_json::Value::Object(usage.filter.clone()),
        json!({ "from": "1970-01-01", "to": "1970-01-02" })
    );
}

#[test]
fn aud_8_2_my_queries_reads_the_queries_of_the_caller_only() {
    let harness = Harness::new();
    read(&harness, AuditReadRequest::Mine(page())).unwrap();
    assert_eq!(
        harness.reader.reads()[0].0,
        Asked::Mine {
            issuer_id: "company".to_owned(),
            subject: "alice".to_owned(),
        }
    );
}

#[test]
fn aud_2_4_nothing_is_read_when_the_record_is_not_confirmed() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let answer = read(&harness, AuditReadRequest::Verify(range()));
    assert_eq!(answer, Err(AuditReadError::Unavailable));
    assert_eq!(harness.reader.reads().len(), 0);
}
