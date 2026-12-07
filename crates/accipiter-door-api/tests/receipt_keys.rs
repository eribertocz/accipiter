//! The document of the receipt keys at `/.well-known/accipiter-receipt-keys`: the JWKS of the
//! receipt component, through the core, without reading any token (RCP-4.3, IDN-1.1).

#![cfg(test)]

mod common;

use std::sync::atomic::Ordering;

use axum::http::StatusCode;
use common::*;

const ROUTE: &str = "/.well-known/accipiter-receipt-keys";

fn query(door: &Harness) -> Reply {
    let headers = [
        ("authorization", bearer(QUERY_TOKEN)),
        ("content-type", "application/json".to_owned()),
    ];
    let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let body = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
                   "query": {"metrics": ["sales.n"]}, "result_format": "json"}"#;
    door.send(request("POST", "/v1/query", &headers, body))
}

#[test]
fn rcp_4_3_the_route_answers_the_document_of_the_receipt_component() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get(ROUTE, &[]);
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    assert_eq!(reply.body, door.data.receipts.document().into_bytes());
    assert_eq!(reply.body, br#"{"keys":[]}"#);
}

#[test]
fn rcp_4_3_a_key_that_signed_a_receipt_is_listed() {
    let door = Harness::start(Mode::Direct);
    assert_eq!(query(&door).status, StatusCode::OK);
    let reply = door.get(ROUTE, &[]);
    assert_eq!(reply.status, StatusCode::OK);
    let document: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    assert_eq!(document["keys"][0]["kid"], TEST_KID);
    assert_eq!(reply.body, door.data.receipts.document().into_bytes());
}

#[test]
fn rcp_4_3_no_authorization_is_needed_and_no_token_is_read() {
    let door = Harness::start(Mode::Direct);
    let without = door.get(ROUTE, &[]);
    let forged = door.get(ROUTE, &[("authorization", "Bearer forged")]);
    assert_eq!(without.status, StatusCode::OK);
    assert_eq!(forged.status, StatusCode::OK);
    assert_eq!(forged.body, without.body);
    assert_eq!(door.events.records(), []);
}

#[test]
fn rcp_4_3_an_unavailable_durable_place_answers_the_storage_code() {
    let door = Harness::start(Mode::Direct);
    door.data.receipts.unavailable.store(true, Ordering::SeqCst);
    let reply = door.get(ROUTE, &[]);
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    let problem = reply.problem();
    assert_eq!(problem["code"], "ACC_OPS_STORAGE_UNAVAILABLE");
    assert_eq!(problem["status"], 503);
    assert_eq!(
        problem["request_id"],
        reply.header("accipiter-request-id").unwrap()
    );
}

#[test]
fn rcp_4_3_the_checks_of_the_route_stay_before_the_document() {
    let door = Harness::start(Mode::Direct);
    let reply = door.get(&format!("{ROUTE}?x=1"), &[]);
    assert_eq!(reply.code(), "ACC_API_UNKNOWN_PARAMETER");
    let typed = [("content-type", "text/plain")];
    let reply = door.send(request("GET", ROUTE, &typed, "x"));
    assert_eq!(reply.code(), "ACC_API_UNSUPPORTED_MEDIA_TYPE");
}
