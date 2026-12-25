//! The two administration routes of the cache over HTTP (CCH-10), with a test cache and a test
//! audit log behind the core.

#![cfg(test)]

mod common;

use accipiter_core::UtcTimestamp;
use accipiter_core::interfaces::{
    AdminAction, AuditEvent, PurgeFailure, PurgeRange, SharedUsage, Status, TierCount,
};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const USAGE: &str = "/v1/admin/cache";
const PURGE: &str = "/v1/admin/cache/purge";

fn call(door: &Harness, method: &str, path: &str, token: &str, body: &str) -> Reply {
    let authorization = bearer(token);
    let mut headers = vec![("authorization", authorization.as_str())];
    if !body.is_empty() {
        headers.push(("content-type", "application/json"));
    }
    door.send(request(method, path, &headers, body))
}

fn purge(door: &Harness, body: &str) -> Reply {
    call(door, "POST", PURGE, ADMIN_TOKEN, body)
}

fn body(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap()
}

/// The `admin` records: their action, whether they say what was purged, and the status of an end
/// record.
fn records(door: &Harness) -> Vec<(String, bool, Option<Status>)> {
    let line = |action: AdminAction, status| (action.action, action.purge.is_some(), status);
    let events = door.data.audit.events().into_iter();
    let records = events.filter_map(|event| match event {
        AuditEvent::AdminStart(action) => Some(line(action, None)),
        AuditEvent::AdminEnd { action, status } => Some(line(action, Some(status))),
        _ => None,
    });
    records.collect()
}

fn error(code: &'static str) -> Status {
    Status::Error { code: code.into() }
}

// Covers: behavior/cache.md#23
#[test]
fn cch_7_1_the_functions_of_the_cache_require_the_admin_scope() {
    let door = Harness::start(Mode::Direct);
    let routes = [
        ("GET", USAGE, "adminCache"),
        ("POST", PURGE, "adminPurgeCache"),
    ];
    for (method, path, _) in routes {
        let reply = call(&door, method, path, QUERY_TOKEN, r#"{"range":"all"}"#);
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
        assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    }
    assert_eq!(*door.data.cache.purges.lock().unwrap(), []);
    let refused = Some(error("ACC_IDN_SCOPE_INSUFFICIENT"));
    let expected = routes.map(|(_, _, action)| (action.to_owned(), false, refused.clone()));
    assert_eq!(records(&door), expected);
}

#[test]
fn cch_10_1_the_usage_of_the_cache_and_of_one_that_is_off() {
    let door = Harness::start(Mode::Direct);
    let usage = || {
        let reply = call(&door, "GET", USAGE, ADMIN_TOKEN, "");
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.header("content-type"), Some("application/json"));
        body(&reply)
    };
    let off = json!({
        "enabled": false, "partition": null, "memory": null, "shared": null, "last_mark": null,
    });
    assert_eq!(usage(), off);
    *door.data.cache.on.lock().unwrap() = true;
    let on = json!({
        "enabled": true,
        "partition": {"dialect": "test", "engine_version": "1.0.0"},
        "memory": {"entries": 1_200, "bytes": 734_003_200, "max_bytes": 2_147_483_648_u64},
        "shared": null,
        "last_mark": 0,
    });
    assert_eq!(usage(), on);
}

#[test]
fn cch_10_1_the_usage_of_the_shared_tier_before_and_after_its_first_pass() {
    let door = Harness::start(Mode::Direct);
    *door.data.cache.on.lock().unwrap() = true;
    let counted = TierCount {
        entries: 7,
        bytes: 9_000,
        counted_at: UtcTimestamp::from_unix_nanoseconds(1_000),
    };
    let expected = [
        json!({"entries": null, "bytes": null, "max_bytes": 53_687_091_200_u64,
            "counted_at": null, "available": true}),
        json!({"entries": 7, "bytes": 9_000, "max_bytes": 53_687_091_200_u64,
            "counted_at": "1970-01-01T00:00:00.000001Z", "available": false}),
    ];
    for (counted, expected) in [None, Some(counted)].into_iter().zip(expected) {
        *door.data.cache.shared.lock().unwrap() = Some(SharedUsage {
            counted,
            max_bytes: 53_687_091_200,
            available: counted.is_none(),
        });
        let reply = call(&door, "GET", USAGE, ADMIN_TOKEN, "");
        assert_eq!(body(&reply)["shared"], expected);
    }
}

#[test]
fn cch_10_2_a_purge_answers_its_mark_and_what_it_covers() {
    let door = Harness::start(Mode::Direct);
    let id = "a".repeat(32);
    let bodies = [
        json!({"range": "all"}),
        json!({"range": "table", "table": "no.table"}),
        json!({"range": "publication", "manifest_id": id}),
    ];
    for (mark, (asked, in_publication)) in bodies
        .iter()
        .zip([json!(null), json!(false), json!(null)])
        .enumerate()
    {
        let reply = purge(&door, &asked.to_string());
        assert_eq!(reply.status, StatusCode::OK);
        let answer = json!({
            "mark": mark + 1,
            "range": asked["range"],
            "table_in_publication": in_publication,
            "removed_here": 12,
            "effective_everywhere_in_seconds": 60,
        });
        assert_eq!(body(&reply), answer);
    }
    let purges = door.data.cache.purges.lock().unwrap();
    assert_eq!(purges.len(), 3);
    assert_eq!(purges[1], PurgeRange::Table("no.table".to_owned()));
}

// Covers: behavior/cache.md#37
#[test]
fn cch_10_3_another_body_is_refused_on_its_member_and_purges_nothing() {
    let door = Harness::start(Mode::Direct);
    let cases = [
        (r#"{"range":"table"}"#, "/table"),
        (
            r#"{"range":"publication","manifest_id":"secret"}"#,
            "/manifest_id",
        ),
        (r#"["secret"]"#, ""),
        ("", ""),
    ];
    for (body, location) in cases {
        let reply = purge(&door, body);
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.code(), "ACC_CCH_PURGE_INVALID");
        assert_eq!(reply.problem()["location"], location);
        assert!(!reply.problem().to_string().contains("secret"));
    }
    assert_eq!(*door.data.cache.purges.lock().unwrap(), []);
    let refused = Some(error("ACC_CCH_PURGE_INVALID"));
    let one = ("adminPurgeCache".to_owned(), false, refused);
    assert_eq!(records(&door), vec![one; cases.len()]);
}

#[test]
fn cch_10_3_a_body_over_the_limit_is_refused_as_too_large() {
    let door = Harness::start(Mode::Direct);
    let long = format!(r#"{{"range":"table","table":"{}"}}"#, "a".repeat(2 << 20));
    let reply = purge(&door, &long);
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.code(), "ACC_REC_REQUEST_TOO_LARGE");
    let refused = Some(error("ACC_REC_REQUEST_TOO_LARGE"));
    assert_eq!(
        records(&door),
        [("adminPurgeCache".to_owned(), false, refused)]
    );
}

#[test]
fn cch_10_3_a_purge_that_is_not_made_says_whether_to_ask_again() {
    let door = Harness::start(Mode::Direct);
    let failing = |failure| *door.data.cache.failure.lock().unwrap() = Some(failure);
    failing(PurgeFailure::Unavailable);
    let reply = purge(&door, r#"{"range":"all"}"#);
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(reply.code(), "ACC_CCH_PURGE_UNAVAILABLE");
    assert!(reply.header("retry-after").is_some());
    failing(PurgeFailure::ManifestUnknown);
    let unknown = json!({"range": "publication", "manifest_id": "a".repeat(32)});
    let reply = purge(&door, &unknown.to_string());
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.problem()["location"], "/manifest_id");
}
