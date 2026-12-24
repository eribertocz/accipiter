//! The two functions of the administrator over the cache through the core: their records and
//! their answers (CCH-7.2, CCH-10).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_core::{AdminReceived, CachePurge, CacheState};
use accipiter_ports::{
    AdminAction, AuditEvent, CachePartition, CacheUsage, ManifestId, MemoryUsage, PurgeFailure,
    PurgeRange, Purged, RecordedIdentity, RecordedPurge, Status,
};
use query_support::{Harness, administrator};

fn received(harness: &Harness, action: &'static str) -> AdminReceived {
    AdminReceived {
        request_id: harness.path.first_stages().start().unwrap(),
        action,
        target: None,
    }
}

/// The answer to a purge, or its code and its location.
type Answered = Result<CachePurge, (String, Option<String>)>;

/// Purges `range`: its answer or its code and its location, and the records of the action.
fn purge(harness: &Harness, range: &PurgeRange) -> (Answered, Vec<AuditEvent>) {
    let received = received(harness, "adminPurgeCache");
    let caller = administrator();
    let purge = harness.path.purge_cache(&received, &caller, range.clone());
    let answered = harness.runtime.block_on(purge);
    let answered = answered.map_err(|error| (error.code.as_str().to_owned(), error.location));
    (answered, harness.audit.events())
}

/// The action of `events`, which are its start and its end, with the marks of each.
fn recorded(events: &[AuditEvent], range: &PurgeRange, mark: Option<u64>, status: &Status) {
    let [AuditEvent::AdminStart(start), end] = events else {
        panic!("a start record and an end record");
    };
    let action = |mark| AdminAction {
        request_id: start.request_id,
        identity: Some(RecordedIdentity::from(&administrator())),
        action: "adminPurgeCache".to_owned(),
        target: None,
        purge: Some(RecordedPurge {
            range: range.clone(),
            mark,
        }),
    };
    assert_eq!(*start, action(None));
    let expected = AuditEvent::AdminEnd {
        action: action(mark),
        status: status.clone(),
    };
    assert_eq!(*end, expected);
}

fn failed(code: &'static str) -> Status {
    Status::Error { code: code.into() }
}

fn made(range: PurgeRange) -> Purged {
    Purged {
        mark: 4,
        range,
        removed_here: 12,
        effective_everywhere_in_seconds: 60,
    }
}

#[test]
fn cch_7_2_a_purge_is_recorded_before_its_mark_and_its_mark_after() {
    let harness = Harness::new();
    let range = PurgeRange::All;
    let purged = made(range.clone());
    *harness.administration.answer.lock().unwrap() = Ok(purged.clone());
    let (answered, events) = purge(&harness, &range);
    let expected = CachePurge {
        purged,
        table_in_publication: None,
    };
    assert_eq!(answered, Ok(expected));
    assert_eq!(
        *harness.administration.purges.lock().unwrap(),
        [(range.clone(), 1)]
    );
    recorded(&events, &range, Some(4), &Status::Ok);
}

// Covers: behavior/cache.md#38
#[test]
fn cch_7_2_with_the_audit_log_down_nothing_is_purged() {
    let harness = Harness::new();
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let (answered, events) = purge(&harness, &PurgeRange::All);
    assert_eq!(answered, Err(("ACC_AUD_UNAVAILABLE".to_owned(), None)));
    assert_eq!(*harness.administration.purges.lock().unwrap(), []);
    assert_eq!(events, []);
}

#[test]
fn cch_10_3_a_purge_that_is_not_made_records_its_code_and_no_mark() {
    let publication = PurgeRange::Publication(ManifestId::new(&"f".repeat(32)).unwrap());
    let cases = [
        (
            PurgeFailure::ManifestUnknown,
            "ACC_CCH_PURGE_INVALID",
            Some("/manifest_id"),
        ),
        (PurgeFailure::Unavailable, "ACC_CCH_PURGE_UNAVAILABLE", None),
    ];
    for (failure, code, location) in cases {
        let harness = Harness::new();
        *harness.administration.answer.lock().unwrap() = Err(failure);
        let (answered, events) = purge(&harness, &publication);
        let location = location.map(str::to_owned);
        assert_eq!(answered, Err((code.to_owned(), location)));
        recorded(&events, &publication, None, &failed(code));
    }
}

// Covers: behavior/cache.md#48
#[test]
fn cch_10_2_a_table_that_the_publication_in_use_does_not_have_is_said() {
    let cases = [
        ("sales.orders", true),
        ("Sales.orders", false),
        ("orders", false),
        // Its `physical` is not its `name` (RCP-2.3).
        ("sales.orders__4f6c20f8", false),
    ];
    for (name, has) in cases {
        let harness = Harness::new();
        let range = PurgeRange::Table(name.to_owned());
        // Also when too many marks made it a purge of everything (CCH-7.4a).
        *harness.administration.answer.lock().unwrap() = Ok(made(PurgeRange::All));
        let (answered, _) = purge(&harness, &range);
        assert_eq!(answered.unwrap().table_in_publication, Some(has), "{name}");
    }
}

#[test]
fn cch_10_1_the_usage_is_recorded_like_every_action() {
    let harness = Harness::new();
    let usage = CacheUsage {
        memory: MemoryUsage {
            entries: 1,
            bytes: 2,
            max_bytes: 3,
        },
        shared: None,
        last_mark: Some(0),
    };
    let ask = || {
        let received = received(&harness, "adminCache");
        let caller = administrator();
        let asked = harness.path.cache_usage(&received, &caller);
        harness.runtime.block_on(asked)
    };
    assert_eq!(ask().unwrap(), None, "off");
    *harness.administration.usage.lock().unwrap() = Some(usage);
    let partition = Some(CachePartition {
        dialect: "test".to_owned(),
        engine_version: "1.0.0".to_owned(),
    });
    assert_eq!(ask().unwrap(), Some(CacheState { partition, usage }));
    assert_eq!(harness.audit.events().len(), 4);
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(ask().unwrap_err().code.as_str(), "ACC_AUD_UNAVAILABLE");
}
