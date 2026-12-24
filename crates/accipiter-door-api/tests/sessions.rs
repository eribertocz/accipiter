//! The session routes over HTTP, with test session functions and a test audit log behind the
//! core (SES-1.2, SES-3.1, SES-3.10, SES-5.2, SES-5.4, SES-5.7, SES-7.2, API-2.3a, AUD-2.5).

#![cfg(test)]

mod common;

use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_core::interfaces::{AuditEvent, SessionEnd, SessionOperation, Status};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

fn call(door: &Harness, method: &str, path: &str, ticket: Option<&str>, body: &str) -> Reply {
    let authorization = bearer(QUERY_TOKEN);
    let mut headers = vec![("authorization", authorization.as_str())];
    if let Some(ticket) = ticket {
        headers.push(("accipiter-session", ticket));
    }
    if !body.is_empty() {
        headers.push(("content-type", "application/json"));
    }
    door.send(request(method, path, &headers, body))
}

fn body(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap()
}

/// The end records of the session routes.
fn records(door: &Harness) -> Vec<SessionEnd> {
    door.data
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::SessionEnd(end) => Some(end),
            _ => None,
        })
        .collect()
}

fn error(code: &'static str) -> Status {
    Status::Error { code: code.into() }
}

#[test]
fn ses_3_8_opening_answers_the_session_with_its_ticket_and_one_end_record() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = call(&door, "POST", "/v1/sessions", Some("ignored-ticket"), "");
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let session = body(&reply);
    assert_eq!(session["contract"], "accipiter.session");
    assert_eq!(session["ticket"], "issued-ticket");
    assert_eq!(session["session_id"], SESSION_ID);
    let calls = door.data.sessions.calls();
    assert!(matches!(calls[..], [(SessionOperation::Open(_), None)]));
    let records = records(&door);
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.action, "openSession");
    assert_eq!(record.status, Status::Ok);
    assert_eq!(record.context.purpose, Purpose::Query);
    assert_eq!(
        record
            .context
            .session_id
            .as_ref()
            .map(accipiter_contracts::Uuid::as_str),
        Some(SESSION_ID)
    );
    assert_eq!(record.pinned.as_ref().unwrap().time_zone, "UTC");
    assert_eq!(record.target, None);
    assert!(record.timings_ms.contains_key("identify"));
    assert!(!format!("{:?}", door.data.audit.events()).contains("issued-ticket"));
}

#[test]
fn ses_3_10_a_body_with_manifest_id_and_at_is_malformed_at_the_root() {
    let door = Harness::start(Mode::Upstream(None));
    let body = r#"{"manifest_id": "m-1", "at": "2026-11-28T08:00:00Z"}"#;
    let reply = call(&door, "POST", "/v1/sessions", None, body);
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_REC_REQUEST_MALFORMED");
    assert_eq!(problem["location"], "");
    assert_eq!(door.data.sessions.calls().len(), 0);
    let records = records(&door);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].action, "openSession");
    assert_eq!(records[0].status, error("ACC_REC_REQUEST_MALFORMED"));
    assert!(records[0].timings_ms.contains_key("receive"));
}

#[test]
fn ses_3_10_the_body_of_opening_is_read_and_handed_to_the_session_component() {
    let door = Harness::start(Mode::Upstream(None));
    let body = r#"{"time_zone": "UTC", "duration_seconds": 60}"#;
    let reply = call(&door, "POST", "/v1/sessions", None, body);
    assert_eq!(reply.status, StatusCode::OK);
    let calls = door.data.sessions.calls();
    let [(SessionOperation::Open(opened), None)] = &calls[..] else {
        panic!("one opening expected: {calls:?}")
    };
    assert_eq!(opened.time_zone.as_ref().unwrap().as_str(), "UTC");
    assert_eq!(opened.duration_seconds.map(u64::from), Some(60));
    let reply = call(&door, "POST", "/v1/sessions", None, r#"{"session": "t"}"#);
    assert_eq!(reply.problem()["location"], "/session");
}

#[test]
fn ses_3_1_a_session_route_requires_query_or_discover() {
    let door = Harness::start(Mode::Upstream(None));
    let authorization = bearer(NO_SCOPE_TOKEN);
    let reply = door.send(request(
        "POST",
        "/v1/sessions",
        &[("authorization", authorization.as_str())],
        "",
    ));
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(door.data.sessions.calls().len(), 0);
    let records = records(&door);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].action, "openSession");
    assert_eq!(records[0].status, error("ACC_IDN_SCOPE_INSUFFICIENT"));
}

#[test]
fn ses_5_7_describing_without_the_header_is_invalid_and_records_the_cause() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = call(&door, "GET", "/v1/sessions/current", None, "");
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.code(), "ACC_SES_TICKET_INVALID");
    let records = records(&door);
    assert_eq!(records[0].action, "describeSession");
    assert_eq!(records[0].status, error("ACC_SES_TICKET_MISSING"));
    assert!(records[0].context.session_id.is_none());
}

#[test]
fn ses_5_1_describing_reads_the_header_and_answers_without_ticket() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = call(
        &door,
        "GET",
        "/v1/sessions/current",
        Some("valid-ticket"),
        "",
    );
    assert_eq!(reply.status, StatusCode::OK);
    let session = body(&reply);
    assert!(session.get("ticket").is_none());
    assert!(session.get("changed").is_none());
    let calls = door.data.sessions.calls();
    assert!(matches!(
        &calls[..],
        [(SessionOperation::Describe, Some(ticket))] if ticket == "valid-ticket"
    ));
    assert_eq!(records(&door)[0].status, Status::Ok);
}

#[test]
fn ses_5_2_news_answers_its_three_members() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = call(&door, "GET", "/v1/sessions/current/news", Some("t"), "");
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        body(&reply),
        json!({"session_id": SESSION_ID, "changed": ["data"], "usable": true})
    );
    assert_eq!(records(&door)[0].action, "sessionNews");
}

#[test]
fn ses_5_4_a_renew_body_with_time_zone_is_malformed_on_it() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = call(
        &door,
        "POST",
        "/v1/sessions/current/renew",
        Some("t"),
        r#"{"time_zone": "UTC"}"#,
    );
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_REC_REQUEST_MALFORMED");
    assert_eq!(problem["location"], "/time_zone");
    assert_eq!(door.data.sessions.calls().len(), 0);
}

#[test]
fn ses_5_3_renewing_records_the_new_session_and_the_presented_one() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = call(&door, "POST", "/v1/sessions/current/renew", Some("t"), "");
    assert_eq!(reply.status, StatusCode::OK);
    let session = body(&reply);
    assert_eq!(session["changed"], json!(["data"]));
    assert_eq!(session["ticket"], "issued-ticket");
    let record = &records(&door)[0];
    assert_eq!(record.action, "renewSession");
    assert_eq!(record.target.as_deref(), Some(PRESENTED_ID));
    assert_eq!(
        record
            .context
            .session_id
            .as_ref()
            .map(accipiter_contracts::Uuid::as_str),
        Some(SESSION_ID)
    );
}

#[test]
fn ses_7_2_closing_answers_204_and_closing_again_is_invalid() {
    let door = Harness::start(Mode::Upstream(None));
    let reply = call(&door, "DELETE", "/v1/sessions/current", Some("t"), "");
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(reply.body.len(), 0);
    let reply = call(
        &door,
        "DELETE",
        "/v1/sessions/current",
        Some(CLOSED_TICKET),
        "",
    );
    assert_eq!(reply.code(), "ACC_SES_TICKET_INVALID");
    let records = records(&door);
    assert_eq!(records[0].action, "closeSession");
    assert_eq!(records[0].status, Status::Ok);
    assert_eq!(records[1].status, error("ACC_SES_TICKET_CLOSED"));
}

#[test]
fn api_2_3a_a_repeated_session_header_is_malformed_at_the_root() {
    let door = Harness::start(Mode::Upstream(None));
    let authorization = bearer(QUERY_TOKEN);
    let headers = [
        ("authorization", authorization.as_str()),
        ("accipiter-session", "one"),
        ("accipiter-session", "two"),
    ];
    let reply = door.send(request("GET", "/v1/sessions/current", &headers, ""));
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_REC_REQUEST_MALFORMED");
    assert_eq!(problem["location"], "");
    assert_eq!(door.data.sessions.calls().len(), 0);
}

#[test]
fn api_2_3a_a_header_that_is_not_a_ticket_is_never_read_as_no_ticket() {
    let door = Harness::start(Mode::Upstream(None));
    let authorization = bearer(ALL_TOKEN);
    let query = json!({
        "contract": "accipiter.request",
        "contract_version": "1.0.0",
        "query": {"metrics": ["n"]}
    })
    .to_string();
    let element = r#"{"kind": "metric", "reference": "ENERGY"}"#;
    for (method, path, body) in [
        ("POST", "/v1/query", query.as_str()),
        ("GET", "/v1/catalog", ""),
        ("POST", "/v1/catalog/element", element),
        ("GET", "/v1/sessions/current", ""),
        ("DELETE", "/v1/sessions/current", ""),
    ] {
        for value in ["", "\u{e9}"] {
            let headers = [
                ("authorization", authorization.as_str()),
                ("content-type", "application/json"),
                ("accipiter-session", value),
            ];
            let reply = door.send(request(method, path, &headers, body));
            assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{path} {value}");
            assert_eq!(reply.code(), "ACC_SES_TICKET_INVALID", "{path} {value}");
        }
    }
}

#[test]
fn api_2_3a_a_ticket_in_the_header_and_the_body_of_a_query_is_malformed_on_session() {
    let door = Harness::start(Mode::Upstream(None));
    let authorization = bearer(QUERY_TOKEN);
    let query = json!({
        "contract": "accipiter.request",
        "contract_version": "1.0.0",
        "query": {"metrics": ["n"]},
        "session": "same-ticket"
    })
    .to_string();
    let headers = [
        ("authorization", authorization.as_str()),
        ("accipiter-session", "same-ticket"),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query", &headers, &query));
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_REC_REQUEST_MALFORMED");
    assert_eq!(problem["location"], "/session");
    let without_header = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
    ];
    let reply = door.send(request("POST", "/v1/query", &without_header, &query));
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "a ticket in the body alone is read"
    );
    let earlier = json!({"contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {}, "time_zone": 3, "session": "t"})
    .to_string();
    let reply = door.send(request("POST", "/v1/query", &headers, &earlier));
    assert_eq!(reply.problem()["location"], "/time_zone");
}

#[test]
fn ses_1_2_the_scopes_come_from_the_token_of_each_request_not_from_the_session() {
    let door = Harness::start(Mode::Upstream(None));
    let query = json!({
        "contract": "accipiter.request",
        "contract_version": "1.0.0",
        "query": {"metrics": ["n"]},
        "session": "one-ticket"
    })
    .to_string();
    let send = |token: &str| {
        let authorization = bearer(token);
        let headers = [
            ("authorization", authorization.as_str()),
            ("content-type", "application/json"),
        ];
        door.send(request("POST", "/v1/query", &headers, &query))
    };
    assert_eq!(send(QUERY_TOKEN).status, StatusCode::OK);
    let without_scope = send(NO_SCOPE_TOKEN);
    assert_eq!(without_scope.status, StatusCode::FORBIDDEN);
    assert_eq!(
        without_scope.problem()["code"],
        "ACC_IDN_SCOPE_INSUFFICIENT"
    );
    assert_eq!(send(QUERY_TOKEN).status, StatusCode::OK);
}
