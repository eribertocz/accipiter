//! The kinds of event, the purpose of every request record, and the chain of each replica
//! (AUD-2.1, AUD-2.1a, AUD-6.1, AUD-6.2).

#![cfg(test)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use accipiter_audit::{
    AdminAction, AuditEvent, GroupCommit, RecordedIdentity, RequestEnd, SessionEnd, Status,
};
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_ports::{AlarmChange, AlarmEvent};
use common::{
    block_on, check_chain, context, group_records, identity, log_over, new_log, recomputed_hash,
    request_id, sealed_start, shutdown, start,
};
use serde_json::{Map, Value, json};

fn admin() -> AuditEvent {
    AuditEvent::AdminStart(AdminAction {
        request_id: Some(request_id(9)),
        identity: Some(RecordedIdentity::from(&identity())),
        action: "adminActivateModel".to_owned(),
        target: None,
        purge: None,
    })
}

fn end_of(number: u16, purpose: Purpose) -> AuditEvent {
    let mut context = context(number);
    context.purpose = purpose;
    AuditEvent::RequestEnd(RequestEnd {
        context,
        status: Status::Ok,
        result: None,
        timings_ms: BTreeMap::new(),
        warnings: Vec::new(),
    })
}

#[test]
fn aud_2_1_request_admin_and_system_events_are_recorded_with_their_kind() {
    let (store, log) = new_log();
    for event in [start(1), admin(), shutdown()] {
        block_on(log.record(&event)).unwrap();
    }
    let records = check_chain(&store, &log);
    let kinds: Vec<&str> = records
        .iter()
        .map(|record| record["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["system", "request", "admin", "system"]);
    assert_eq!(records[0]["asked"]["action"], "startup");
    assert_eq!(records[3]["asked"]["action"], "shutdown");
}

#[test]
fn ops_5_7_an_alarm_that_opens_and_closes_leaves_two_system_records_without_detail() {
    let (store, log) = new_log();
    for change in [AlarmChange::Opened, AlarmChange::Closed] {
        let alarm_type = "value_search_field_excluded";
        block_on(log.record(&AuditEvent::Alarm(AlarmEvent { alarm_type, change }))).unwrap();
    }
    let records = check_chain(&store, &log);
    for (record, state) in records[1..].iter().zip(["open", "closed"]) {
        assert_eq!(record["kind"], "system");
        let asked = json!({"action": "alarm", "target": "value_search_field_excluded"});
        assert_eq!(record["asked"], asked);
        assert_eq!(record["outcome"], json!({"status": "ok", "alarm": state}));
    }
    assert_eq!(records.len(), 3);
}

// Covers: behavior/limits/circuit-breaker.md#8
#[test]
fn lim_9_6_a_circuit_breaker_that_opens_and_closes_leaves_two_system_records() {
    let (store, log) = new_log();
    for opened in [true, false] {
        let source = "gold".to_owned();
        block_on(log.record(&AuditEvent::SourceCircuit { source, opened })).unwrap();
    }
    let records = check_chain(&store, &log);
    let actions = ["source_circuit_opened", "source_circuit_closed"];
    for (record, action) in records[1..].iter().zip(actions) {
        assert_eq!(record["kind"], "system");
        assert_eq!(record["asked"], json!({"action": action, "target": "gold"}));
        assert_eq!(record["outcome"], json!({"status": "ok"}));
    }
    assert_eq!(records.len(), 3);
}

#[test]
fn aud_2_1a_every_request_record_carries_its_purpose() {
    let (store, log) = new_log();
    let purposes = [
        (Purpose::Query, "query"),
        (Purpose::Discover, "discover"),
        (Purpose::Warm, "warm"),
        (Purpose::Rehearsal, "rehearsal"),
        (Purpose::Repeat, "repeat"),
        (Purpose::ExportDownload, "export_download"),
    ];
    for (number, (purpose, _)) in (1..).zip(purposes) {
        block_on(log.record(&end_of(number, purpose))).unwrap();
    }
    let rejection = AuditEvent::Rejection {
        context: context(7),
        code: "ACC_IDN_TOKEN_EXPIRED",
    };
    let session = AuditEvent::SessionEnd(SessionEnd {
        context: context(8),
        action: "openSession",
        target: None,
        pinned: None,
        status: Status::Ok,
        timings_ms: BTreeMap::new(),
    });
    for event in [start(6), rejection, session] {
        block_on(log.record(&event)).unwrap();
    }
    let records = check_chain(&store, &log);
    let requests: Vec<&Map<String, Value>> = records
        .iter()
        .filter(|record| record["kind"] == "request")
        .collect();
    assert_eq!(requests.len(), 9);
    for (record, (_, text)) in requests.iter().zip(purposes) {
        assert_eq!(record["purpose"], text);
    }
    for record in &requests[6..] {
        assert_eq!(record["purpose"], "query");
    }
    assert!(
        records
            .iter()
            .filter(|record| record["kind"] != "request")
            .all(|record| !record.contains_key("purpose"))
    );
}

#[test]
fn aud_6_1_each_replica_writes_its_own_chain_numbered_from_one() {
    let bench = common::bench(GroupCommit::new(0, 256, 2_000).unwrap());
    let settings = GroupCommit::new(0, 256, 2_000).unwrap();
    let other = Arc::new(log_over(&bench.store, &bench.time, 11, settings));
    for number in 1..=3 {
        block_on(bench.log.record(&start(number))).unwrap();
        block_on(other.record(&start(number + 10))).unwrap();
    }
    assert_ne!(bench.log.chain_id(), other.chain_id());
    for log in [&bench.log, &other] {
        let chain_id = log.chain_id().to_string();
        let records: Vec<Map<String, Value>> = bench
            .store
            .stored()
            .into_iter()
            .flat_map(|(_, bytes)| group_records(&bytes))
            .filter(|record| record["chain_id"] == chain_id.as_str())
            .collect();
        let numbers: Vec<u64> = records
            .iter()
            .map(|record| record["seq"].as_u64().unwrap())
            .collect();
        assert_eq!(numbers, [1, 2, 3, 4], "{chain_id}");
    }
}

#[test]
fn aud_6_2_each_record_holds_the_hash_of_the_previous_one_and_its_own_over_the_sealed_part() {
    let bench = common::bench(GroupCommit::new(0, 256, 2_000).unwrap());
    for number in 1..=3 {
        block_on(bench.log.record(&sealed_start(number))).unwrap();
    }
    let records: Vec<Map<String, Value>> = bench
        .store
        .stored()
        .into_iter()
        .flat_map(|(_, bytes)| group_records(&bytes))
        .collect();
    assert_eq!(records[0]["prev_hash"], Value::Null);
    assert_eq!(records[0]["asked"]["action"], "startup");
    for pair in records.windows(2) {
        assert_eq!(pair[1]["prev_hash"], pair[0]["hash"]);
    }
    for record in &records {
        assert_eq!(record["hash"], recomputed_hash(record).as_str());
    }
    assert!(
        records[1..]
            .iter()
            .all(|record| record.contains_key("sealed"))
    );
}
