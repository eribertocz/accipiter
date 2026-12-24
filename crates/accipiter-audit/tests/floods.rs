//! Rejections grouped per origin, code and minute, and the `security` records (AUD-2.1,
//! AUD-2.3).

#![cfg(test)]

mod common;

use std::time::Duration;

use accipiter_audit::{AuditEvent, GroupCommit, GroupedRejection, RejectionOrigin, SecurityRecord};
use accipiter_contracts::documents::audit_record::{AuditRecord, Purpose};
use accipiter_ports::{DroppedScope, IssuerId, Scope};
use common::{Bench, block_on, context, group_records, settle};
use serde_json::{Map, Value, json};

/// The seconds from the instant of the tests, 12:00:03.1, to the end of its minute.
const TO_MINUTE_END: Duration = Duration::from_millis(56_900);

fn bench() -> Bench {
    common::bench(GroupCommit::new(0, 256, 2_000).unwrap())
}

fn rejection(number: u16, address: &str, code: &'static str) -> GroupedRejection {
    GroupedRejection {
        context: context(number),
        origin: RejectionOrigin::of(address.parse().unwrap()),
        code,
    }
}

fn records(bench: &Bench) -> Vec<Map<String, Value>> {
    bench
        .store
        .stored()
        .iter()
        .flat_map(|(_, bytes)| group_records(bytes))
        .collect()
}

/// The grouped records, by origin and code, with their count.
fn grouped(bench: &Bench) -> Vec<(String, String, u64)> {
    records(bench)
        .iter()
        .filter(|record| record["outcome"].get("count").is_some())
        .map(|record| {
            (
                record["asked"]["origin"].as_str().unwrap().to_owned(),
                record["outcome"]["code"].as_str().unwrap().to_owned(),
                record["outcome"]["count"].as_u64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn aud_2_3_the_rejections_of_one_origin_code_and_minute_are_one_record_with_their_count() {
    let bench = bench();
    block_on(async {
        bench.log.start().await.unwrap();
        for number in 0..10_000_u16 {
            let address = format!("2001:db8:1:2::{:x}", number % 50);
            let rejection = rejection(number, &address, "ACC_IDN_TOO_MANY_FAILURES");
            bench.log.count_rejection(&rejection);
        }
        bench
            .log
            .count_rejection(&rejection(1, "192.0.2.1", "ACC_LIM_RATE"));
        settle().await;
        assert_eq!(records(&bench).len(), 1, "nothing before the minute ends");
        bench.time.advance(TO_MINUTE_END);
        settle().await;
    });
    let mut found = grouped(&bench);
    found.sort();
    assert_eq!(
        found,
        [
            ("192.0.2.1".to_owned(), "ACC_LIM_RATE".to_owned(), 1),
            (
                "2001:db8:1:2::/64".to_owned(),
                "ACC_IDN_TOO_MANY_FAILURES".to_owned(),
                10_000
            ),
        ]
    );
    let mut identifiers = Vec::new();
    for record in records(&bench).iter().skip(1) {
        accipiter_contracts::read_value::<AuditRecord>(&Value::Object(record.clone())).unwrap();
        let request_id = record["request_id"].as_str().unwrap().to_owned();
        assert_ne!(request_id, common::request_id(1).to_string(), "its own");
        identifiers.push(request_id);
        assert_eq!(record["kind"], "request");
        assert_eq!(record["phase"], "end");
        assert_eq!(record["purpose"], "query");
        assert_eq!(record["outcome"]["status"], "error");
        assert!(record.get("identity").is_none());
    }
    identifiers.dedup();
    assert_eq!(identifiers.len(), 2);
}

#[test]
fn aud_2_3_each_utc_minute_has_its_own_record() {
    let bench = bench();
    block_on(async {
        bench.log.start().await.unwrap();
        let mut first = rejection(1, "192.0.2.9", "ACC_LIM_RATE");
        first.context.purpose = Purpose::Discover;
        bench.log.count_rejection(&first);
        bench.time.advance(TO_MINUTE_END);
        settle().await;
        bench
            .log
            .count_rejection(&rejection(2, "192.0.2.9", "ACC_LIM_RATE"));
        bench
            .log
            .count_rejection(&rejection(3, "192.0.2.9", "ACC_LIM_RATE"));
        bench.time.advance(Duration::from_secs(60));
        settle().await;
    });
    let found = grouped(&bench);
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].2, found[1].2), (1, 2));
    assert_eq!(records(&bench)[1]["purpose"], "discover");
}

#[test]
fn aud_2_3_at_shutdown_the_minute_in_progress_is_written_before_the_final_record() {
    let bench = bench();
    block_on(async {
        bench.log.start().await.unwrap();
        bench
            .log
            .count_rejection(&rejection(1, "192.0.2.1", "ACC_IDN_TOO_MANY_FAILURES"));
        bench.log.close().await.unwrap();
    });
    let records = records(&bench);
    assert_eq!(records.len(), 3);
    assert_eq!(records[1]["outcome"]["count"], 1);
    assert_eq!(records[2]["asked"]["action"], "shutdown");
}

#[test]
fn aud_2_1_a_security_record_for_a_braked_origin_and_for_scopes_above_the_ceiling() {
    let bench = bench();
    let brake = SecurityRecord::Brake {
        origin: RejectionOrigin::of("2001:db8:1:2::7".parse().unwrap()),
    };
    let ceiling = SecurityRecord::ScopeAboveCeiling {
        issuer_id: IssuerId::new("partners".to_owned()).unwrap(),
        scopes_dropped: vec![DroppedScope::Service(Scope::Admin), DroppedScope::Foreign],
    };
    for event in [brake, ceiling] {
        block_on(bench.log.record(&AuditEvent::Security(event))).unwrap();
    }
    let records = records(&bench);
    for record in &records[1..] {
        accipiter_contracts::read_value::<AuditRecord>(&Value::Object(record.clone())).unwrap();
        assert_eq!(record["kind"], "security");
        assert!(record.get("outcome").is_none());
        assert!(record.get("purpose").is_none());
    }
    assert_eq!(
        records[1]["asked"],
        json!({"action": "brake", "origin": "2001:db8:1:2::/64"})
    );
    assert_eq!(
        records[2]["asked"],
        json!({"action": "scope_above_ceiling",
               "scopes_dropped": ["accipiter:admin", "<foreign>"]})
    );
    assert_eq!(records[2]["identity"], json!({"issuer_id": "partners"}));
}

#[test]
fn cch_4_3_the_security_record_of_a_corrupt_entry_says_nothing_of_the_data() {
    let bench = bench();
    let event = AuditEvent::Security(SecurityRecord::CacheEntryCorrupt);
    block_on(bench.log.record(&event)).unwrap();
    let records = records(&bench);
    let record = &records[1];
    accipiter_contracts::read_value::<AuditRecord>(&Value::Object(record.clone())).unwrap();
    assert_eq!(record["kind"], "security");
    assert_eq!(record["asked"], json!({"action": "cache_entry_corrupt"}));
    for absent in ["outcome", "purpose", "identity", "sealed"] {
        assert!(!record.contains_key(absent), "{absent}");
    }
}
