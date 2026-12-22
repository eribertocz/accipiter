//! The signed summary of a session over the real components (RCP-6.8a, TST-2.9): the request,
//! the decoding of a compact JWS and the checks of the reproduction gate.

use accipiter_contracts::SessionTicket;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_core::QueryPath;
use accipiter_core::interfaces::{SessionOperation, SessionReply};
use serde_json::{Value, json};

use crate::session_pin_support::{analyst, block_on};

/// The header and the payload of the compact JWS `compact`.
pub fn decoded(compact: &str) -> (Value, Value) {
    let part = |index: usize| {
        let text = compact.split('.').nth(index).unwrap();
        let bytes = accipiter_contracts::base64::decode_url(text).unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    (part(0), part(1))
}

/// The signed summary of the session of `ticket` on `path`, decoded (RCP-6.8a).
fn summarize(path: &QueryPath, ticket: &SessionTicket) -> (Value, Value) {
    let received = path.received_session(
        path.receive(Door::Api, Purpose::Query).unwrap().request_id,
        Door::Api,
        "sessionSummary",
    );
    let operation = SessionOperation::Summary;
    let reply = block_on(path.session(&received, &analyst(), &operation, Some(ticket))).unwrap();
    let SessionReply::Summary(summary) = reply else {
        panic!("the summary answers a summary");
    };
    decoded(summary.as_str())
}

/// TST-2.9 and RCP-6.8a: the same request twice in one session has one fingerprint, and the
/// signed summary of the session lists both receipts, and no receipt of a request without the
/// ticket.
pub fn tst_2_9_the_repeat_and_the_summary_of_the_session(
    path: &QueryPath,
    ticket: &SessionTicket,
    manifest_id: &str,
    first: &Value,
    second: &Value,
) {
    assert_eq!(
        first["result"]["fingerprint"],
        second["result"]["fingerprint"]
    );
    assert_ne!(first["receipt_id"], second["receipt_id"]);
    let (header, payload) = summarize(path, ticket);
    assert_eq!(header["typ"], "accipiter-session-summary+jws");
    assert_eq!(header["alg"], "EdDSA");
    assert_eq!(payload["session_id"], first["session_id"]);
    assert_eq!(payload["pinned"]["manifest_id"], manifest_id);
    let entry = |receipt: &Value| {
        json!({
            "receipt_id": receipt["receipt_id"],
            "delivered_at": receipt["delivered_at"],
            "fingerprint": receipt["result"]["fingerprint"],
        })
    };
    assert_eq!(payload["receipts"], json!([entry(first), entry(second)]));
}
