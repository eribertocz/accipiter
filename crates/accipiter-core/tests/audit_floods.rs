//! Rejections by the brake and by the per-minute limit, counted by origin instead of recorded
//! alone, and the `security` records of stage 2 (AUD-2.1, AUD-2.3).

#![cfg(test)]

mod query_support;

use accipiter_ports::{AuditEvent, DroppedScope, LimitRejection, Scope, SecurityRecord};
use query_support::{Harness, ORIGIN, header, query_body};

fn security(harness: &Harness) -> Vec<SecurityRecord> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::Security(record) => Some(record),
            _ => None,
        })
        .collect()
}

#[test]
fn aud_2_1_aud_2_3_the_21st_invalid_token_is_braked_and_counted_by_its_origin() {
    let harness = Harness::new();
    for _ in 0..21 {
        let received = harness.receive();
        let refused =
            harness
                .runtime
                .block_on(harness.path.identify(&received, ORIGIN, header("forged")));
        assert!(refused.is_err());
    }
    let records = security(&harness);
    assert_eq!(
        records.len(),
        1,
        "one record when the origin becomes braked"
    );
    let SecurityRecord::Brake { origin } = &records[0] else {
        panic!("a brake record");
    };
    assert_eq!(origin.as_str(), "198.51.100.7");
    let grouped = harness.audit.grouped.lock().unwrap().clone();
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].code, "ACC_IDN_TOO_MANY_FAILURES");
    assert_eq!(grouped[0].origin.as_str(), "198.51.100.7");
    let alone = harness
        .audit
        .events()
        .iter()
        .filter(|event| matches!(event, AuditEvent::RequestEnd(_)))
        .count();
    assert_eq!(alone, 20, "the 20 invalid tokens keep their own records");
}

#[test]
fn aud_2_3_a_rejection_by_the_per_minute_limit_is_counted_by_its_origin() {
    let harness = Harness::new();
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 17,
    });
    let received = harness.receive();
    let identity = harness
        .runtime
        .block_on(harness.path.identify(&received, ORIGIN, header("valid")))
        .unwrap();
    let request = query_support::request(&query_body(""));
    let outcome = harness
        .runtime
        .block_on(harness.path.query(&received, &identity, &request));
    assert_eq!(outcome.unwrap_err().code.as_str(), "ACC_LIM_RATE");
    let grouped = harness.audit.grouped.lock().unwrap().clone();
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].code, "ACC_LIM_RATE");
    assert_eq!(grouped[0].origin.as_str(), "198.51.100.7");
    assert_eq!(grouped[0].context.request_id, received.request_id);
    assert!(
        harness
            .audit
            .events()
            .iter()
            .all(|event| !matches!(event, AuditEvent::RequestEnd(_))),
        "not recorded alone"
    );
}

#[test]
fn aud_2_1_the_scopes_dropped_by_the_ceiling_have_one_security_record() {
    let harness = Harness::new();
    let received = harness.receive();
    harness
        .runtime
        .block_on(harness.path.identify(&received, ORIGIN, header("ceiling")))
        .unwrap();
    let records = security(&harness);
    assert_eq!(records.len(), 1);
    let SecurityRecord::ScopeAboveCeiling {
        issuer_id,
        scopes_dropped,
    } = &records[0]
    else {
        panic!("a scope_above_ceiling record");
    };
    assert_eq!(issuer_id.as_str(), "company");
    assert_eq!(
        scopes_dropped,
        &[DroppedScope::Service(Scope::Admin), DroppedScope::Foreign]
    );
}
