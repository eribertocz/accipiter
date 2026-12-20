//! What the start record of a request hands the audit log to seal: the request without its
//! ticket, and the security context handed to the compiler (AUD-3.2).

#![cfg(test)]

mod query_support;

use accipiter_ports::AuditEvent;
use query_support::{Harness, query_body};
use serde_json::json;

/// The ticket the request presents.
const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";

#[test]
fn aud_3_2_the_start_record_seals_the_request_without_its_ticket_and_the_security_context() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(&format!(r#", "session": "{TICKET}""#)));
    assert!(outcome.is_ok());
    let events = harness.audit.events();
    let start = events
        .iter()
        .find_map(|event| match event {
            AuditEvent::RequestStart(start) => Some(start),
            _ => None,
        })
        .unwrap();
    let document = start.sealed.as_ref().unwrap().document();
    assert_eq!(
        document["request"]["query"],
        json!({"metrics": ["sales.n"]})
    );
    assert_eq!(document["request"]["contract"], "accipiter.request");
    assert!(document["request"].get("session").is_none(), "no ticket");
    assert_eq!(
        document["security_context"],
        json!({
            "subject": "company:alice",
            "roles": ["analyst"],
            "attributes": {"region": "north"}
        })
    );
    assert!(!format!("{start:?}").contains("north"), "no value in a log");
}
