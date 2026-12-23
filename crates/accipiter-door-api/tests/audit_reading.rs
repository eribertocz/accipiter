//! The reads of the audit log through the API door: the request read, the `audit_read` record
//! written before the answer, the pages, the verification answer and the codes (AUD-8.1a,
//! AUD-8.2a, AUD-8.3a, AUD-8.5a, AUD-2.4).

#![cfg(test)]

mod common;

use accipiter_core::interfaces::AuditEvent;
use accipiter_core::{Discrepancy, DiscrepancyKind, Verification};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const RANGE: &str = r#""from": "2026-11-28T00:00:00Z", "to": "2026-11-29T00:00:00Z""#;

fn post(door: &Harness, path: &str, token: &str, body: &str) -> Reply {
    let authorization = bearer(token);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
    ];
    door.send(request("POST", path, &headers, body))
}

fn json_of(reply: &Reply) -> Value {
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    serde_json::from_slice(&reply.body).unwrap()
}

fn audit_reads(door: &Harness) -> Vec<String> {
    door.data
        .audit
        .events()
        .iter()
        .filter_map(|event| match event {
            AuditEvent::AuditRead(read) => Some(read.action.operation().to_owned()),
            _ => None,
        })
        .collect()
}

#[test]
fn aud_8_1a_a_search_answers_pages_with_their_cursor_and_records_each_read() {
    let door = Harness::start(Mode::Direct);
    let records: Vec<_> = (1..=5)
        .map(|seq| json!({ "seq": seq }).as_object().unwrap().clone())
        .collect();
    *door.data.reader.records.lock().unwrap() = records;
    let body = format!(r#"{{{RANGE}, "kind": "request", "limit": 2}}"#);
    let first = json_of(&post(&door, "/v1/audit/search", ALL_TOKEN, &body));
    assert_eq!(first["records"], json!([{ "seq": 1 }, { "seq": 2 }]));
    let cursor = first["next_cursor"].as_str().unwrap().to_owned();
    let body = format!(r#"{{{RANGE}, "kind": "request", "limit": 2, "cursor": "{cursor}"}}"#);
    let second = json_of(&post(&door, "/v1/audit/search", ALL_TOKEN, &body));
    assert_eq!(second["records"], json!([{ "seq": 3 }, { "seq": 4 }]));
    assert_eq!(audit_reads(&door), ["searchAudit", "searchAudit"]);
    assert_eq!(*door.data.reader.recorded_before.lock().unwrap(), [1, 2]);
}

#[test]
fn aud_8_1a_invalid_searches_and_ranges_answer_their_codes() {
    let door = Harness::start(Mode::Direct);
    let reply = post(
        &door,
        "/v1/audit/search",
        ALL_TOKEN,
        &format!(r#"{{{RANGE}, "issuer_id": "corp"}}"#),
    );
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.code(), "ACC_AUD_SEARCH_INVALID");
    let reply = post(
        &door,
        "/v1/audit/search",
        ALL_TOKEN,
        &format!(r#"{{{RANGE}, "cursor": "x"}}"#),
    );
    assert_eq!(reply.code(), "ACC_AUD_SEARCH_INVALID");
    let reply = post(&door, "/v1/audit/search", ALL_TOKEN, "{}");
    assert_eq!(reply.code(), "ACC_AUD_RANGE_REQUIRED");
    let reply = post(
        &door,
        "/v1/audit/verify",
        ALL_TOKEN,
        r#"{"from": "2026-11-28T00:00:00Z"}"#,
    );
    assert_eq!(reply.code(), "ACC_AUD_RANGE_REQUIRED");
    let reply = door.get("/v1/audit/mine", &[("authorization", &bearer(QUERY_TOKEN))]);
    assert_eq!(reply.code(), "ACC_AUD_RANGE_REQUIRED");
    let reply = door.get("/v1/usage", &[("authorization", &bearer(ALL_TOKEN))]);
    assert_eq!(reply.code(), "ACC_AUD_RANGE_REQUIRED");
    assert_eq!(
        audit_reads(&door),
        ["searchAudit"],
        "only the read that reached the reader"
    );
}

#[test]
fn aud_8_1_the_reads_require_their_scopes() {
    let door = Harness::start(Mode::Direct);
    let body = format!("{{{RANGE}}}");
    for path in ["/v1/audit/search", "/v1/audit/verify"] {
        let reply = post(&door, path, QUERY_TOKEN, &body);
        assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT", "{path}");
    }
    let reply = door.get("/v1/usage", &[("authorization", &bearer(QUERY_TOKEN))]);
    assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    assert_eq!(audit_reads(&door).len(), 0);
}

#[test]
fn aud_8_5_either_scope_alone_reads_the_usage_statistics() {
    let door = Harness::start(Mode::Direct);
    let usage = "/v1/usage?from=2026-11-28&to=2026-11-29";
    for token in [OPERATE_TOKEN, ADMIN_TOKEN] {
        json_of(&door.get(usage, &[("authorization", &bearer(token))]));
    }
    assert_eq!(audit_reads(&door), ["usage", "usage"]);
    let reply = door.get(usage, &[("authorization", &bearer(NO_SCOPE_TOKEN))]);
    assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
}

#[test]
fn aud_8_3a_verify_answers_intact_or_the_first_discrepancy_after_its_record() {
    let door = Harness::start(Mode::Direct);
    let body = format!("{{{RANGE}}}");
    *door.data.reader.verification.lock().unwrap() = Verification {
        discrepancy: None,
        open_chains: vec!["a".to_owned()],
        timestamps: accipiter_core::TimestampReport::default(),
    };
    let intact = json_of(&post(&door, "/v1/audit/verify", ALL_TOKEN, &body));
    assert_eq!(
        intact,
        json!({
            "status": "intact",
            "open_chains": ["a"],
            "timestamps": { "invalid": [], "missing": [] },
        })
    );
    *door.data.reader.verification.lock().unwrap() = Verification {
        discrepancy: Some(Discrepancy::Record {
            kind: DiscrepancyKind::RecordHash,
            chain_id: "a".to_owned(),
            seq: 7,
        }),
        open_chains: vec!["a".to_owned()],
        timestamps: accipiter_core::TimestampReport::default(),
    };
    let broken = json_of(&post(&door, "/v1/audit/verify", ALL_TOKEN, &body));
    assert_eq!(
        broken,
        json!({
            "status": "broken",
            "code": "ACC_AUD_INTEGRITY_BROKEN",
            "discrepancy": { "kind": "record_hash", "chain_id": "a", "seq": 7 },
            "open_chains": ["a"],
            "timestamps": { "invalid": [], "missing": [] },
        })
    );
    assert_eq!(audit_reads(&door), ["verifyAudit", "verifyAudit"]);
}

#[test]
fn aud_8_2a_my_queries_and_usage_take_their_query_parameters() {
    let door = Harness::start(Mode::Direct);
    let query = bearer(QUERY_TOKEN);
    let mine = "/v1/audit/mine?from=2026-11-28T00:00:00Z&to=2026-11-29T00:00:00Z&limit=5";
    let reply = json_of(&door.get(mine, &[("authorization", &query)]));
    assert_eq!(reply, json!({ "queries": [], "next_cursor": null }));
    let all = bearer(ALL_TOKEN);
    let usage = "/v1/usage?from=2026-11-28&to=2026-11-29";
    let reply = json_of(&door.get(usage, &[("authorization", &all)]));
    assert_eq!(reply, json!({ "metrics": [], "dimensions": [] }));
    let other = door.get(
        "/v1/usage?from=2026-11-28&to=2026-11-29&door=api",
        &[("authorization", &all)],
    );
    assert_eq!(other.code(), "ACC_API_UNKNOWN_PARAMETER");
    assert_eq!(audit_reads(&door), ["myQueries", "usage"]);
}
