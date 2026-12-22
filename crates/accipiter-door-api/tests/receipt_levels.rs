//! The auditor and operator levels of a receipt and the comparison of two requests through the
//! API door (RCP-6.4a, RCP-6.5a, RCP-6.6, RCP-6.7a, AUD-5.3): their scopes, their bodies, their
//! answers as JSON, and no value of a sealed part in any answer (test cases 6, 7, 8, 21, 22 and
//! 23 of `levels-and-functions.md`, through the test components).

#![cfg(test)]

mod common;

use accipiter_core::interfaces::{AuditEvent, ReadAction};
use accipiter_core::{Scope, Subject};
use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

const FIRST: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000001";
const SECOND: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000002";
const UNKNOWN: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000009";

/// A request whose filter compares a personal field with a value.
const ANA: &str = r#"{"contract":"accipiter.request","contract_version":"1.0.0","query":{"metrics":["sales.n"],"where":"orders.email = 'ana@example.com'"}}"#;
const LUIS: &str = r#"{"contract":"accipiter.request","contract_version":"1.0.0","query":{"metrics":["sales.n"],"where":"orders.email = 'luis@example.com'"}}"#;

/// The values of the sealed parts kept by [`kept`]: none may appear in an answer.
const SEALED_VALUES: [&str; 3] = ["ana@example.com", "luis@example.com", "zone-secret-7731"];

fn alice() -> accipiter_core::Identity {
    let mut alice = identity(&[Scope::Query]);
    alice
        .attributes
        .insert("zone".to_owned(), json!("zone-secret-7731"));
    alice
}

fn bob() -> accipiter_core::Identity {
    let mut bob = identity(&[Scope::Query]);
    bob.subject = Subject::new("bob".to_owned()).unwrap();
    bob.roles.insert("manager".to_owned());
    bob
}

/// A door that keeps [`FIRST`] and [`SECOND`] of alice, with personal filter values.
fn kept() -> Harness {
    let door = Harness::start(Mode::Direct);
    door.data.keep_request(FIRST, 7, &alice(), ANA);
    door.data.keep_request(SECOND, 9, &alice(), LUIS);
    door
}

fn get(door: &Harness, token: &str, path: &str) -> Reply {
    door.get(path, &[("authorization", &bearer(token))])
}

fn compare(door: &Harness, token: &str, body: &str) -> Reply {
    let authorization = bearer(token);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
    ];
    door.send(request("POST", "/v1/receipts/compare", &headers, body))
}

fn answer(reply: &Reply) -> Value {
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(reply.header("content-type"), Some("application/json"));
    serde_json::from_slice(&reply.body).unwrap()
}

fn reads(door: &Harness) -> Vec<ReadAction> {
    door.data
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::AuditRead(read) => Some(read.action),
            _ => None,
        })
        .collect()
}

fn pair(first: &str, second: &str) -> String {
    json!({"first": first, "second": second}).to_string()
}

#[test]
fn rcp_6_6_the_full_receipt_answers_after_its_audit_read_record() {
    let door = kept();
    let full = answer(&get(
        &door,
        ALL_TOKEN,
        &format!("/v1/receipts/{FIRST}/full"),
    ));
    assert_eq!(full["receipt"]["receipt_id"], FIRST);
    assert_eq!(full["regeneration_notice"], Value::Null);
    assert_eq!(
        full["identity"],
        json!({"issuer_id": "company", "subject": "alice", "actor": null})
    );
    assert_eq!(full["lineage"], json!([{"output": "n"}]));
    assert_eq!(reads(&door), [ReadAction::GetFullReceipt]);
}

#[test]
fn rcp_6_5_the_technical_receipt_shows_the_sql_with_the_value_masked() {
    let door = kept();
    let path = format!("/v1/receipts/{FIRST}/technical");
    let technical = answer(&get(&door, ALL_TOKEN, &path));
    assert_eq!(
        technical["sql"],
        "SELECT count(*) AS n FROM sales.orders WHERE email = $1"
    );
    assert_eq!(technical["parameters"][0]["value"], "<masked>");
    assert_eq!(reads(&door), [ReadAction::GetTechnicalReceipt]);
}

#[test]
fn rcp_6_4_each_level_requires_its_scope() {
    let door = kept();
    for path in [
        format!("/v1/receipts/{FIRST}/full"),
        format!("/v1/receipts/{FIRST}/technical"),
    ] {
        let reply = get(&door, QUERY_TOKEN, &path);
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
    }
    let reply = get(&door, ALL_TOKEN, &format!("/v1/receipts/{UNKNOWN}/full"));
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.code(), "ACC_RCP_NOT_FOUND");
    assert_eq!(reads(&door).len(), 0);
}

#[test]
fn rcp_6_7a_a_body_that_is_not_two_request_ids_is_malformed() {
    let door = kept();
    for body in [
        "{}",
        r#"{"first":"a"}"#,
        r#"{"first":"a","second":2}"#,
        "[]",
    ] {
        let reply = compare(&door, QUERY_TOKEN, body);
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.code(), "ACC_RCP_MALFORMED");
    }
    let reply = compare(&door, NO_SCOPE_TOKEN, &pair(FIRST, SECOND));
    assert_eq!(reply.code(), "ACC_IDN_SCOPE_INSUFFICIENT");
}

#[test]
fn rcp_6_7a_a_user_is_told_only_that_the_query_differs() {
    let door = kept();
    let answer = answer(&compare(&door, QUERY_TOKEN, &pair(FIRST, SECOND)));
    assert_eq!(
        answer,
        json!({
            "first": FIRST,
            "second": SECOND,
            "same_result": true,
            "differences": ["query"],
            "permissions_detail": null,
        })
    );
    assert_eq!(reads(&door).len(), 0);
}

#[test]
fn err_1_7_comparing_a_request_of_another_user_is_not_found_like_a_missing_one() {
    let door = kept();
    door.data
        .keep_request(UNKNOWN.replace('9', "8").as_str(), 11, &bob(), ANA);
    let theirs = compare(&door, QUERY_TOKEN, &pair(FIRST, &UNKNOWN.replace('9', "8")));
    let missing = compare(&door, QUERY_TOKEN, &pair(FIRST, UNKNOWN));
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    assert_eq!(theirs.code(), "ACC_RCP_NOT_FOUND");
    let without_id = |reply: &Reply| {
        let mut problem = reply.problem();
        problem["request_id"] = Value::Null;
        problem
    };
    assert_eq!(without_id(&theirs), without_id(&missing));
}

#[test]
fn rcp_6_7a_an_auditor_comparing_two_identities_sees_names_and_is_recorded() {
    let door = kept();
    let third = UNKNOWN.replace('9', "8");
    door.data.keep_request(&third, 11, &bob(), ANA);
    let answer = answer(&compare(&door, ALL_TOKEN, &pair(FIRST, &third)));
    assert_eq!(answer["differences"], json!(["permissions"]));
    assert_eq!(
        answer["permissions_detail"],
        json!({
            "roles_added": ["manager"],
            "roles_removed": [],
            "scopes_added": [],
            "scopes_removed": [],
            "attributes_changed": ["zone"],
        })
    );
    assert_eq!(reads(&door), [ReadAction::CompareReceipts]);
}

#[test]
fn aud_5_3_no_answer_of_any_route_holds_a_sealed_value() {
    let door = kept();
    let third = UNKNOWN.replace('9', "8");
    door.data.keep_request(&third, 11, &bob(), LUIS);
    let replies = [
        get(&door, ALL_TOKEN, &format!("/v1/receipts/{FIRST}/full")),
        get(
            &door,
            ALL_TOKEN,
            &format!("/v1/receipts/{SECOND}/technical"),
        ),
        get(&door, ALL_TOKEN, &format!("/v1/receipts/{FIRST}")),
        compare(&door, QUERY_TOKEN, &pair(FIRST, SECOND)),
        compare(&door, ALL_TOKEN, &pair(FIRST, &third)),
        compare(&door, ALL_TOKEN, r#"{"first": 1}"#),
        get(
            &door,
            ALL_TOKEN,
            "/v1/audit/mine?from=2026-01-01T00:00:00Z&to=2026-01-02T00:00:00Z",
        ),
    ];
    for reply in replies {
        let text = String::from_utf8_lossy(&reply.body);
        for value in SEALED_VALUES {
            assert!(!text.contains(value), "{text}");
        }
    }
}
