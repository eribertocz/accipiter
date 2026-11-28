//! ENG-3.10: `Debug` never shows a signature, a ticket or a result value.

#![cfg(test)]

mod common;

use accipiter_contracts::documents::audit_seal::AuditSeal;
use accipiter_contracts::documents::receipt::Receipt;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::documents::result::QueryResult;
use accipiter_contracts::documents::session::Session;
use accipiter_contracts::read_value;
use common::read_json;
use serde_json::json;

#[test]
fn eng_3_10_session_debug_hides_the_ticket() {
    let mut document = read_json("examples/session.json");
    document["ticket"] = json!("ticket-secret-content");
    let session = read_value::<Session>(&document).unwrap();
    let shown = format!("{session:?}");
    assert!(!shown.contains("ticket-secret-content"), "{shown}");
    assert!(shown.contains("SessionTicket(<hidden>)"), "{shown}");
}

#[test]
fn eng_3_10_request_debug_hides_the_session_ticket() {
    let mut document = read_json("examples/request.json");
    document["session"] = json!("ticket-secret-content");
    let shown = format!("{:?}", read_value::<Request>(&document).unwrap());
    assert!(!shown.contains("ticket-secret-content"), "{shown}");
}

#[test]
fn eng_3_10_result_debug_hides_the_signed_receipt_and_the_values() {
    let result = read_value::<QueryResult>(&read_json("examples/result.json")).unwrap();
    let shown = format!("{result:?}");
    for hidden in ["eyJhbGciOiJFZERTQSJ9", "c2ln", "North", "1250000.50"] {
        assert!(!shown.contains(hidden), "{shown}");
    }
    assert!(shown.contains("2 rows"), "{shown}");
}

#[test]
fn eng_3_10_receipt_and_seal_debug_show_no_signature() {
    let receipt = read_value::<Receipt>(&read_json("examples/receipt.json")).unwrap();
    assert!(!format!("{receipt:?}").to_lowercase().contains("signature"));
    let mut document = read_json("examples/audit_seal.json");
    document["tsa_token"] = json!("token-secret-content");
    let shown = format!("{:?}", read_value::<AuditSeal>(&document).unwrap());
    assert!(
        !shown.contains("c2ln") && !shown.contains("token-secret-content"),
        "{shown}"
    );
}
