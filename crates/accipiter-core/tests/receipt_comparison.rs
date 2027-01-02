//! Compare through the core: in what two kept requests differ, the detail of the permissions for
//! an auditor only and by name only, and the same not-found for a request the caller may not
//! compare and for one that does not exist (RCP-6.7, RCP-6.7a, ERR-1.7).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::{AuditCaller, Comparison, Identity};
use accipiter_ports::{AuditEvent, ReadAction, Scope, Subject};
use query_support::{Harness, Kept, identity};
use serde_json::{Map, Value, json};

const FIRST: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000001";
const SECOND: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000002";
const UNKNOWN: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000009";

/// A request with a personal filter value, `where` a comparison of an e-mail address.
const WITH_FILTER: &str = r#"{"contract":"accipiter.request","contract_version":"1.0.0","query":{"metrics":["sales.n"],"where":"orders.email = 'ana@example.com'"}}"#;
const OTHER_FILTER: &str = r#"{"contract":"accipiter.request","contract_version":"1.0.0","query":{"metrics":["sales.n"],"where":"orders.email = 'luis@example.com'"}}"#;

fn auditor() -> Identity {
    Identity {
        subject: Subject::new("auditor-1".to_owned()).unwrap(),
        scopes: BTreeSet::from([Scope::Audit]),
        ..identity()
    }
}

fn other_user() -> Identity {
    Identity {
        subject: Subject::new("bob".to_owned()).unwrap(),
        ..identity()
    }
}

type Compared = Result<Map<String, Value>, Box<ErrorDocument>>;

fn compare(harness: &Harness, caller: &Identity, first: &str, second: &str) -> Compared {
    let request_id = harness.path.first_stages().start().unwrap();
    let caller = AuditCaller {
        request_id,
        door: Door::Api,
        identity: caller,
    };
    let comparison = Comparison {
        first: first.to_owned(),
        second: second.to_owned(),
    };
    harness
        .runtime
        .block_on(harness.path.compare_receipts(caller, &comparison))
}

fn reads(harness: &Harness) -> Vec<ReadAction> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::AuditRead(read) => Some(read.action),
            _ => None,
        })
        .collect()
}

/// Keeps [`FIRST`] and [`SECOND`], the second changed by `change`.
fn two(change: impl FnOnce(&mut Kept)) -> Harness {
    let harness = Harness::new();
    harness.keep(&Kept::new(FIRST, 7));
    let mut second = Kept::new(SECOND, 9);
    change(&mut second);
    harness.keep(&second);
    harness
}

#[test]
fn rcp_6_7a_the_same_request_twice_differs_in_nothing() {
    let harness = two(|_| {});
    let answer = compare(&harness, &identity(), FIRST, SECOND).unwrap();
    assert_eq!(
        Value::Object(answer),
        json!({
            "first": FIRST,
            "second": SECOND,
            "same_result": true,
            "differences": [],
            "permissions_detail": null,
        })
    );
    assert_eq!(reads(&harness).len(), 0);
}

#[test]
fn rcp_6_7_requests_that_differ_only_in_roles_tell_a_user_only_that_permissions_differ() {
    let harness = two(|second| {
        second.identity.roles.insert("manager".to_owned());
    });
    let answer = compare(&harness, &identity(), FIRST, SECOND).unwrap();
    assert_eq!(answer["differences"], json!(["permissions"]));
    assert_eq!(answer["permissions_detail"], Value::Null);
}

#[test]
fn rcp_6_7a_an_attribute_value_that_changed_is_a_difference_of_permissions() {
    let harness = two(|second| {
        second
            .identity
            .attributes
            .insert("region".to_owned(), json!("south"));
    });
    let answer = compare(&harness, &identity(), FIRST, SECOND).unwrap();
    assert_eq!(answer["differences"], json!(["permissions"]));
    let text = serde_json::to_string(&answer).unwrap();
    assert!(!text.contains("south") && !text.contains("north"), "{text}");
}

#[test]
fn rcp_6_7a_requests_that_differ_only_in_a_personal_filter_value_differ_in_query() {
    let harness = Harness::new();
    let mut first = Kept::new(FIRST, 7);
    first.body = WITH_FILTER.to_owned();
    first.fingerprint = "acc-fp2:ana".to_owned();
    let mut second = Kept::new(SECOND, 9);
    second.body = OTHER_FILTER.to_owned();
    second.fingerprint = "acc-fp2:luis".to_owned();
    harness.keep(&first);
    harness.keep(&second);
    let answer = compare(&harness, &identity(), FIRST, SECOND).unwrap();
    assert_eq!(answer["differences"], json!(["query"]));
    assert_eq!(answer["same_result"], false);
    let text = serde_json::to_string(&answer).unwrap();
    assert!(!text.contains("ana@example.com"), "{text}");
    assert!(!text.contains("luis@example.com"), "{text}");
    assert_eq!(harness.regeneration.history.unseals(), 2);
}

// Covers: behavior/receipt/result-fingerprint.md#9
#[test]
fn rcp_3_4a_fingerprints_of_different_algorithms_are_neither_equal_nor_different() {
    let same_result = |second: &str| {
        let harness = two(|kept| kept.fingerprint = second.to_owned());
        let answer = compare(&harness, &identity(), FIRST, SECOND).unwrap();
        assert_eq!(answer["differences"], json!([]), "{second}");
        answer["same_result"].clone()
    };
    assert_eq!(same_result("acc-fp1:one"), Value::Null);
    assert_eq!(same_result("acc-fp2:one"), true);
    assert_eq!(same_result("acc-fp2:two"), false);
}

#[test]
fn rcp_3_4a_two_receipts_of_an_earlier_version_are_still_compared() {
    let harness = Harness::new();
    for (request_id, seq) in [(FIRST, 7), (SECOND, 9)] {
        let mut kept = Kept::new(request_id, seq);
        kept.fingerprint = "acc-fp1:one".to_owned();
        harness.keep(&kept);
    }
    let answer = compare(&harness, &identity(), FIRST, SECOND).unwrap();
    assert_eq!(answer["same_result"], true);
}

#[test]
fn rcp_6_7a_differences_are_listed_in_their_order() {
    let harness = two(|second| {
        second.body = WITH_FILTER.to_owned();
        second.identity.scopes.insert(Scope::Export);
    });
    {
        let mut payloads = harness.receipts.payloads.lock().unwrap();
        let (_, payload) = payloads.last_mut().unwrap();
        payload.insert(
            "engine".to_owned(),
            json!({"dialect": "test", "version": "2"}),
        );
        payload.insert("manifest_id".to_owned(), json!("other"));
    }
    let answer = compare(&harness, &identity(), FIRST, SECOND).unwrap();
    assert_eq!(
        answer["differences"],
        json!(["query", "data", "engine", "permissions"])
    );
}

#[test]
fn err_1_7_a_request_of_another_user_is_not_found_like_one_that_does_not_exist() {
    let harness = two(|second| second.identity = other_user());
    let theirs = compare(&harness, &identity(), FIRST, SECOND).unwrap_err();
    let missing = compare(&harness, &identity(), FIRST, UNKNOWN).unwrap_err();
    assert_eq!(theirs.code.as_str(), "ACC_RCP_NOT_FOUND");
    let mut theirs = serde_json::to_value(&*theirs).unwrap();
    let mut missing = serde_json::to_value(&*missing).unwrap();
    theirs["request_id"] = Value::Null;
    missing["request_id"] = Value::Null;
    assert_eq!(theirs, missing);
    assert_eq!(
        harness.regeneration.history.unseals(),
        2,
        "the caller's own request, once per call"
    );
}

#[test]
fn rcp_6_7a_an_auditor_compares_two_identities_by_names_only_and_is_recorded_first() {
    let harness = two(|second| {
        second.identity = other_user();
        second.identity.roles = BTreeSet::from(["manager".to_owned()]);
        second.identity.scopes = BTreeSet::from([Scope::Query, Scope::Export]);
        second
            .identity
            .attributes
            .insert("region".to_owned(), json!("south"));
        second
            .identity
            .attributes
            .insert("team".to_owned(), json!("blue-team"));
    });
    let answer = compare(&harness, &auditor(), FIRST, SECOND).unwrap();
    assert_eq!(
        answer["permissions_detail"],
        json!({
            "roles_added": ["manager"],
            "roles_removed": ["analyst"],
            "scopes_added": ["accipiter:export"],
            "scopes_removed": [],
            "attributes_changed": ["region", "team"],
        })
    );
    let text = serde_json::to_string(&answer).unwrap();
    for value in ["north", "south", "blue-team"] {
        assert!(!text.contains(value), "{text}");
    }
    assert_eq!(reads(&harness), [ReadAction::CompareReceipts]);
    let filter = harness
        .audit
        .events()
        .into_iter()
        .find_map(|event| match event {
            AuditEvent::AuditRead(read) => Some(read.filter),
            _ => None,
        });
    assert_eq!(
        Value::Object(filter.unwrap()),
        json!({"first": FIRST, "second": SECOND})
    );
}

#[test]
fn rcp_6_7a_an_auditor_over_their_own_requests_is_not_recorded() {
    let harness = Harness::new();
    let mut first = Kept::new(FIRST, 7);
    first.identity = auditor();
    let mut second = Kept::new(SECOND, 9);
    second.identity = auditor();
    harness.keep(&first);
    harness.keep(&second);
    let answer = compare(&harness, &auditor(), FIRST, SECOND).unwrap();
    assert!(answer["permissions_detail"].is_object());
    assert_eq!(reads(&harness).len(), 0);
}

#[test]
fn rcp_6_7a_nothing_is_delivered_when_the_auditor_read_cannot_be_recorded() {
    let harness = two(|second| second.identity = other_user());
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let failure = compare(&harness, &auditor(), FIRST, SECOND).unwrap_err();
    assert_eq!(failure.code.as_str(), "ACC_AUD_UNAVAILABLE");
}
