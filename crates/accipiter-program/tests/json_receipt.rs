//! The functions that read a kept receipt find the one of a `json` result (API-4.1, RCP-6.4a,
//! RCP-6.7a, RCP-6.8a), through the real API door of a replica (see `isolation_support`).

#![cfg(test)]

mod discover_support;
mod isolation_support;
mod session_pin_support;

use isolation_support::exchanges::Call;
use isolation_support::{Replica, question};
use serde_json::{Value, json};

const READER: &str = "reader-north";

/// The payload of the compact JWS `compact`.
fn payload_of(compact: &str) -> Value {
    let part = compact.split('.').nth(1).unwrap();
    let bytes = accipiter_contracts::base64::decode_url(part).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// The `request_id` of a `json` query of the reader, with the members `extra`, and the payload
/// of the receipt in its document.
fn json_result(replica: &Replica, extra: &str) -> (String, Value) {
    let token = Some(replica.profile(READER).token.as_str());
    let body = question("total_amount", "json", extra);
    let answer = replica.send(&Call::new("POST", "/v1/query", token).with_body(&body));
    assert_eq!(answer.status, 200, "{}", answer.text());
    let request_id = answer.header("accipiter-request-id").unwrap().to_owned();
    let receipt = answer.json()["receipt"].as_str().unwrap().to_owned();
    (request_id, payload_of(&receipt))
}

#[test]
fn api_4_1_the_full_level_of_a_json_result_is_found() {
    let Some(replica) = Replica::start("json-receipt-full") else {
        return;
    };
    let (request_id, payload) = json_result(&replica, "");
    let token = Some(replica.profile("auditor").token.as_str());
    let path = format!("/v1/receipts/{request_id}/full");
    let full = replica.send(&Call::new("GET", &path, token));
    assert_eq!(full.status, 200, "{}", full.text());
    assert_eq!(full.json()["receipt"], payload);
}

#[test]
fn api_4_1_two_json_results_are_compared() {
    let Some(replica) = Replica::start("json-receipt-compare") else {
        return;
    };
    let (first, _) = json_result(&replica, "");
    let (second, _) = json_result(&replica, "");
    let token = Some(replica.profile(READER).token.as_str());
    let body = json!({"first": first, "second": second}).to_string();
    let compared = replica.send(&Call::new("POST", "/v1/receipts/compare", token).with_body(&body));
    assert_eq!(compared.status, 200, "{}", compared.text());
    assert_eq!(compared.json()["same_result"], true);
}

#[test]
fn api_4_1_the_session_summary_lists_a_json_result() {
    let Some(replica) = Replica::start("json-receipt-summary") else {
        return;
    };
    let token = Some(replica.profile(READER).token.as_str());
    let opened = replica.send(&Call::new("POST", "/v1/sessions", token));
    assert_eq!(opened.status, 200, "{}", opened.text());
    let session = opened.json();
    let ticket = session["ticket"].as_str().unwrap();
    let (_, payload) = json_result(&replica, &format!(r#", "session": "{ticket}""#));
    let call = Call::new("GET", "/v1/sessions/current/summary", token).with_ticket(ticket);
    let answer = replica.send(&call);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let summary = payload_of(&answer.text());
    let listed = summary["receipts"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "{summary}");
    assert_eq!(listed[0]["receipt_id"], payload["receipt_id"]);
}
