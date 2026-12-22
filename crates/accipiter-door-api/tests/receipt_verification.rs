//! Verify through the API door (RCP-6.2a): any valid token, the body `{"receipt": ...}`, the
//! answer object, `ACC_RCP_MALFORMED` for any other body, and nothing recorded (test cases 1, 12,
//! 13, 14 and 15 of `levels-and-functions.md`, through the receipt component of the tests).

#![cfg(test)]

mod common;

use axum::http::StatusCode;
use common::*;
use serde_json::{Value, json};

fn verify(door: &Harness, token: &str, body: &str) -> Reply {
    let authorization = bearer(token);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
    ];
    door.send(request("POST", "/v1/receipts/verify", &headers, body))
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

#[test]
fn rcp_6_2a_any_valid_token_verifies_a_receipt() {
    let door = Harness::start(Mode::Direct);
    let reply = verify(&door, NO_SCOPE_TOKEN, r#"{"receipt": "in-force.b.c"}"#);
    assert_eq!(
        answer(&reply),
        json!({
            "valid": true,
            "reason": null,
            "receipt_id": TEST_RECEIPT_ID,
            "key": { "kid": TEST_KID, "in_force": true },
            "trustworthy": true,
            "notices": ["repeat_unavailable"],
        })
    );
    assert!(reply.header("accipiter-request-id").is_some());
    assert_eq!(door.data.audit.events().len(), 0);
    let reply = door.send(request("POST", "/v1/receipts/verify", &[], "{}"));
    assert_eq!(reply.code(), "ACC_IDN_TOKEN_MISSING");
}

#[test]
fn rcp_6_2a_test_case_1_a_receipt_that_does_not_verify_answers_valid_false() {
    let door = Harness::start(Mode::Direct);
    let reply = verify(&door, QUERY_TOKEN, r#"{"receipt": "x.b.c"}"#);
    assert_eq!(
        answer(&reply),
        json!({
            "valid": false,
            "reason": "bad_signature",
            "receipt_id": null,
            "key": null,
            "trustworthy": null,
            "notices": null,
        })
    );
}

#[test]
fn rcp_6_2a_test_case_14_a_key_revoked_later_is_in_force_only_with_the_kept_start_record() {
    let door = Harness::start(Mode::Direct);
    let body = r#"{"receipt": "revoked-later.b.c"}"#;
    let unbacked = answer(&verify(&door, QUERY_TOKEN, body));
    assert_eq!(unbacked["key"]["in_force"], false);
    assert_eq!(unbacked["trustworthy"], false);
    assert_eq!(unbacked["valid"], true);
    door.data
        .reader
        .kept_starts
        .lock()
        .unwrap()
        .push((TEST_RECEIPT_ID.to_owned(), test_audit_link()));
    let backed = answer(&verify(&door, QUERY_TOKEN, body));
    assert_eq!(backed["key"]["in_force"], true);
    assert_eq!(backed["trustworthy"], true);
}

#[test]
fn rcp_6_2a_test_case_13_a_body_without_receipt_is_malformed() {
    let door = Harness::start(Mode::Direct);
    for body in [
        "{}",
        "",
        r#"{"receipt": 3}"#,
        r#"{"receipt": "a.b.c", "more": true}"#,
        r#"{"receipt": "a.b"}"#,
        "[]",
    ] {
        let reply = verify(&door, QUERY_TOKEN, body);
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply.code(), "ACC_RCP_MALFORMED", "{body}");
    }
}
