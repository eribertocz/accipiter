//! Retrieving a receipt and the summary of a session over HTTP, with the test components of the
//! data request path behind the core (RCP-6.1, RCP-6.8, RCP-6.8a, TST-2.9; test cases 4, 11 and
//! 25 of `levels-and-functions.md`).

#![cfg(test)]

mod common;

use accipiter_core::interfaces::{AuditEvent, SessionEnd, Status};
use axum::http::StatusCode;
use common::*;

const TICKET: &str = "a-ticket";

fn query(door: &Harness, token: &str, format: &str, ticket: Option<&str>) -> Reply {
    let authorization = bearer(token);
    let mut headers = vec![
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
    ];
    if let Some(ticket) = ticket {
        headers.push(("accipiter-session", ticket));
    }
    let body = format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"metrics": ["sales.n"]}}, "result_format": "{format}"}}"#
    );
    let reply = door.send(request("POST", "/v1/query", &headers, &body));
    assert_eq!(reply.status, StatusCode::OK);
    reply
}

fn summary(door: &Harness, ticket: Option<&str>) -> Reply {
    let authorization = bearer(QUERY_TOKEN);
    let mut headers = vec![("authorization", authorization.as_str())];
    if let Some(ticket) = ticket {
        headers.push(("accipiter-session", ticket));
    }
    door.send(request("GET", "/v1/sessions/current/summary", &headers, ""))
}

/// The receipts the test summary lists, in its order.
fn listed(reply: &Reply) -> Vec<String> {
    let text = String::from_utf8(reply.body.clone()).unwrap();
    let receipts = text
        .strip_prefix(&format!("summary.{SESSION_ID}."))
        .unwrap()
        .to_owned();
    if receipts.is_empty() {
        return Vec::new();
    }
    receipts.split(',').map(str::to_owned).collect()
}

fn receipt(door: &Harness, request_id: &str, token: &str) -> Reply {
    door.get(
        &format!("/v1/receipts/{request_id}"),
        &[("authorization", &bearer(token))],
    )
}

fn summary_ends(door: &Harness) -> Vec<SessionEnd> {
    door.data
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::SessionEnd(end) if end.action == "sessionSummary" => Some(end),
            _ => None,
        })
        .collect()
}

#[test]
fn rcp_6_1_test_case_4_another_users_receipt_answers_as_a_nonexistent_one() {
    let door = Harness::start(Mode::Direct);
    let made = query(&door, QUERY_TOKEN, "arrow", None);
    let request_id = made.header("accipiter-request-id").unwrap();
    let other = receipt(&door, request_id, OTHER_QUERY_TOKEN);
    let unknown = receipt(&door, "01890a5d-ac96-774b-bcce-b302099a8057", QUERY_TOKEN);
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    assert_eq!(other.status, unknown.status);
    let without_id = |reply: &Reply| {
        let mut problem = reply.problem();
        problem.as_object_mut().unwrap().remove("request_id");
        problem
    };
    assert_eq!(without_id(&other)["code"], "ACC_RCP_NOT_FOUND");
    assert_eq!(without_id(&other), without_id(&unknown));
}

#[test]
fn rcp_6_8a_test_case_25_the_summary_without_the_session_header_is_invalid() {
    let door = Harness::start(Mode::Direct);
    let reply = summary(&door, None);
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.code(), "ACC_SES_TICKET_INVALID");
    let ends = summary_ends(&door);
    assert_eq!(ends.len(), 1);
    assert_eq!(
        ends[0].status,
        Status::Error {
            code: "ACC_SES_TICKET_MISSING".into()
        }
    );
}

#[test]
fn rcp_6_8_test_case_11_the_summary_of_a_dashboard_of_eight_queries() {
    let door = Harness::start(Mode::Direct);
    let mut receipts = Vec::new();
    for _ in 0..8 {
        let made = query(&door, QUERY_TOKEN, "arrow", Some(TICKET));
        let request_id = made.header("accipiter-request-id").unwrap();
        let kept = receipt(&door, request_id, QUERY_TOKEN);
        receipts.push(String::from_utf8(kept.body).unwrap());
    }
    query(&door, QUERY_TOKEN, "arrow", None);
    query(&door, OTHER_QUERY_TOKEN, "arrow", Some(TICKET));
    let reply = summary(&door, Some(TICKET));
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/jose"));
    let mut listed = listed(&reply);
    listed.sort();
    receipts.sort();
    assert_eq!(
        listed, receipts,
        "the caller's eight receipts of the session"
    );
    let ends = summary_ends(&door);
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].status, Status::Ok);
}

#[test]
fn rcp_6_8a_a_session_without_receipts_gives_an_empty_list() {
    let door = Harness::start(Mode::Direct);
    let reply = summary(&door, Some(TICKET));
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(listed(&reply), Vec::<String>::new());
}

#[test]
fn tst_2_9_the_same_request_twice_in_a_session_has_one_fingerprint_and_both_are_listed() {
    let door = Harness::start(Mode::Direct);
    let first = query(&door, QUERY_TOKEN, "arrow", Some(TICKET));
    let second = query(&door, QUERY_TOKEN, "arrow", Some(TICKET));
    let receipts: Vec<String> = [&first, &second]
        .iter()
        .map(|made| {
            let request_id = made.header("accipiter-request-id").unwrap();
            String::from_utf8(receipt(&door, request_id, QUERY_TOKEN).body).unwrap()
        })
        .collect();
    let fingerprint = |receipt: &str| receipt.rsplit('.').next().unwrap().to_owned();
    assert_eq!(fingerprint(&receipts[0]), fingerprint(&receipts[1]));
    assert_ne!(receipts[0], receipts[1]);
    let mut listed = listed(&summary(&door, Some(TICKET)));
    listed.sort();
    let mut expected = receipts;
    expected.sort();
    assert_eq!(listed, expected);
}
