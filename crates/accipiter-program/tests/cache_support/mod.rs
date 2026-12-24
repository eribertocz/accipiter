//! What the tests of the result cache ask and compare, over the replica of `isolation_support`.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

use accipiter_contracts::base64;
use serde_json::Value;

use crate::isolation_support::Replica;
use crate::isolation_support::exchanges::{Answer, Call};

/// The scopes of a user who asks.
pub const READER: [&str; 2] = ["accipiter:discover", "accipiter:query"];
/// The body of the request of `query`, in `format`.
fn body(query: &str, format: &str) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {query}, "result_format": "{format}"}}"#
    )
}

pub fn ask(replica: &Replica, token: &str, query: &str, format: &str) -> Answer {
    let body = body(query, format);
    replica.send(&Call::new("POST", "/v1/query", Some(token)).with_body(&body))
}

/// The compact receipt of `answer`: in its document, or kept when the format is `arrow`.
pub fn compact(replica: &Replica, token: &str, answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{}", answer.text());
    let media_type = answer.header("content-type").unwrap();
    if media_type.contains("json") {
        return answer.json()["receipt"].as_str().unwrap().to_owned();
    }
    let path = format!("/v1/receipts/{}", id(answer));
    replica
        .send(&Call::new("GET", &path, Some(token)))
        .text()
        .trim()
        .to_owned()
}

/// The payload of the receipt of `answer`.
pub fn receipt(replica: &Replica, token: &str, answer: &Answer) -> Value {
    let compact = compact(replica, token, answer);
    let payload = base64::decode_url(compact.split('.').nth(1).unwrap()).unwrap();
    serde_json::from_slice(&payload).unwrap()
}

pub fn id(answer: &Answer) -> &str {
    answer.header("accipiter-request-id").unwrap()
}

/// `bytes` with every occurrence of `text` left out.
fn without(bytes: &[u8], text: &str) -> Vec<u8> {
    let mut left = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(byte) = rest.first() {
        if let Some(after) = rest.strip_prefix(text.as_bytes()) {
            rest = after;
        } else {
            left.push(*byte);
            rest = &rest[1..];
        }
    }
    left
}

/// The body of `answer` without its identifier and its signed receipt.
pub fn delivered(replica: &Replica, token: &str, answer: &Answer) -> Vec<u8> {
    let compact = compact(replica, token, answer);
    without(&without(&answer.body, &compact), id(answer))
}

/// What a receipt states apart from its identifier and its instants, its place in the audit log
/// and whether the result came from the cache.
pub fn comparable(mut receipt: Value) -> Value {
    for member in [
        "receipt_id",
        "computed_at",
        "delivered_at",
        "reference_time",
        "audit_link",
        "cache",
    ] {
        receipt.as_object_mut().unwrap().remove(member);
    }
    receipt
}
