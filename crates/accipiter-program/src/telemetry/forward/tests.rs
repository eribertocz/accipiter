//! Forwarding the audit log to a test OTLP receiver in the test process, by the test clock
//! (AUD-8.6 to AUD-8.9; test cases 9 and 11 to 14 of `reading-and-expiry.md`).

mod doubles;
mod logs;

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{
    AuditEvent, AuditLog, ForwardSettings, ForwardStatus, GroupCommit, MasterKey, RequestContext,
    Sealing, search_json,
};
use accipiter_contracts::RequestId;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_core::SeededRandomness;
use serde_json::{Map, Value, json};
use tokio::task::JoinHandle;

use super::{ForwardTarget, OtlpAuditDestination};
use crate::telemetry::OtlpEndpoint;
use crate::telemetry::endpoint::LOGS_PATH;
use crate::telemetry::tests::receiver::{Behavior, Receiver};
use crate::telemetry::tests::started;
use doubles::{Memory, START, Time};
use logs::{ReceivedLog, received_logs};

type TestLog = AuditLog<Memory, Time, Time>;

/// The longest wait for a record, 30 s: no retry of AUD-8.9 waits as long, so a test tells the
/// two waits apart.
const CONFIRM_TIMEOUT_MS: u64 = 30_000;

/// An invented value of the secret `audit.forward.authorization`.
const AUTHORIZATION: &str = "Bearer invented-siem-token-5521";

/// Runs `future` on a runtime of two threads, each with the subscriber of the calling thread.
fn run<F: Future>(future: F) -> F::Output {
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .on_thread_start(move || {
            std::mem::forget(tracing::dispatcher::set_default(&dispatch));
        })
        .build()
        .unwrap()
        .block_on(future)
}

/// Waits, ten seconds at most, until `condition` holds.
async fn eventually(mut condition: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the condition never held");
}

/// A started audit log over `store`, by `time`, whose chain is drawn from `seed`.
async fn started_log(store: &Memory, time: &Time, seed: u64) -> Arc<TestLog> {
    let log = AuditLog::with_group_commit(
        store.clone(),
        time.clone(),
        time.clone(),
        Sealing::new(
            MasterKey::new([0x5a; 32]),
            Arc::new(SeededRandomness::new(seed)),
        ),
        GroupCommit::new(0, 256, CONFIRM_TIMEOUT_MS).unwrap(),
    )
    .unwrap();
    log.start().await.unwrap();
    Arc::new(log)
}

/// A rejected request: one `request` record.
fn rejection(number: u16) -> AuditEvent {
    AuditEvent::Rejection {
        context: RequestContext {
            request_id: RequestId::parse(&format!("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f{number:04x}"))
                .unwrap(),
            purpose: Purpose::Query,
            door: Door::Api,
            lane: None,
            identity: None,
            session_id: None,
            action: None,
        },
        code: "ACC_IDN_TOKEN_EXPIRED",
    }
}

/// Runs the forwarder of `log` to `receiver` on a task of its own.
fn forwarding(log: &TestLog, receiver: &Receiver, time: &Time) -> (ForwardStatus, JoinHandle<()>) {
    let endpoint = OtlpEndpoint::new(&receiver.endpoint, true).unwrap();
    let instance = log.chain_id().to_string();
    let target = ForwardTarget {
        endpoint: &endpoint,
        authorization: Some(AUTHORIZATION),
        instance: &instance,
        exchange_time: Duration::from_secs(2),
    };
    let destination = OtlpAuditDestination::new(&target, Arc::new(time.clone())).unwrap();
    let forwarder = log.forwarder(destination, ForwardSettings::default());
    let status = forwarder.status();
    (status, tokio::spawn(forwarder.run()))
}

/// Every log record the receiver accepted, in order.
fn accepted(receiver: &Receiver) -> Vec<ReceivedLog> {
    receiver
        .received()
        .iter()
        .filter(|request| request.path == LOGS_PATH)
        .flat_map(|request| received_logs(&request.body))
        .collect()
}

/// The (`chain_id`, `seq`) of every accepted log record, in order.
fn identities(receiver: &Receiver) -> Vec<(String, u64)> {
    accepted(receiver)
        .iter()
        .map(|log| {
            let chain_id = log.attributes["accipiter.audit.chain_id"].as_str().unwrap();
            let seq = log.attributes["accipiter.audit.seq"].as_u64().unwrap();
            (chain_id.to_owned(), seq)
        })
        .collect()
}

fn own(log: &TestLog, seqs: std::ops::RangeInclusive<u64>) -> Vec<(String, u64)> {
    seqs.map(|seq| (log.chain_id().to_string(), seq)).collect()
}

/// The stored record `seq` of the chain of `log`.
fn stored_record(store: &Memory, log: &TestLog, seq: u64) -> Map<String, Value> {
    let key = format!("audit/{}/{seq:020}.json", log.chain_id());
    let Value::Array(mut group) = serde_json::from_slice(&store.get(&key).unwrap()).unwrap() else {
        panic!("a group is an array")
    };
    let Value::Object(record) = group.remove(0) else {
        panic!("a record is an object")
    };
    record
}

#[test]
fn aud_8_7_case_11_a_request_record_reaches_the_receiver_as_one_log_record() {
    let receiver = Receiver::start(Behavior::Answering);
    run(async {
        let (store, time) = (Memory::default(), Time::new());
        let log = started_log(&store, &time, 3).await;
        log.record(&rejection(1)).await.unwrap();
        let (_, task) = forwarding(&log, &receiver, &time);
        eventually(|| accepted(&receiver).len() == 2).await;
        task.abort();
        let request = receiver.on(LOGS_PATH).remove(0);
        assert_eq!(request.content_type, "application/x-protobuf");
        let sent = accepted(&receiver).remove(1);
        let record = stored_record(&store, &log, 2);
        assert_eq!(Some(sent.body.clone()), search_json(&record));
        assert!(!sent.body.contains("sealed"));
        assert_eq!(sent.event_name, "accipiter.audit.record");
        assert_eq!(sent.severity, 9);
        assert_eq!(i128::from(sent.time), START);
        assert_eq!(i128::from(sent.observed), START);
        let chain_id = log.chain_id().to_string();
        let expected = json!({
            "accipiter.audit.chain_id": chain_id,
            "accipiter.audit.seq": 2,
            "accipiter.audit.category": "request",
            "accipiter.audit.hash": record["hash"],
        });
        assert_eq!(json!(sent.attributes), expected);
        let resource = json!({
            "service.name": "accipiter",
            "service.version": env!("CARGO_PKG_VERSION"),
            "service.instance.id": chain_id,
        });
        assert_eq!(json!(sent.resource), resource);
    });
}

#[test]
fn aud_8_7_case_14_the_secret_is_the_authorization_header_and_nowhere_else() {
    let general = Receiver::start(Behavior::Answering);
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, restricted) = started(Some(&general.endpoint), Duration::from_secs(2));
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        run(async {
            let (store, time) = (Memory::default(), Time::new());
            let log = started_log(&store, &time, 4).await;
            log.record(&rejection(1)).await.unwrap();
            let (_, task) = forwarding(&log, &receiver, &time);
            eventually(|| accepted(&receiver).len() == 2).await;
            task.abort();
        });
    });
    telemetry.flush();
    let sent = receiver.on(LOGS_PATH);
    assert!(
        sent.iter()
            .all(|request| request.authorization.as_deref() == Some(AUTHORIZATION))
    );
    let secret = "invented-siem-token-5521";
    for request in general.received() {
        let body = String::from_utf8_lossy(&request.body);
        assert!(!body.contains(secret), "{}", request.path);
    }
    assert!(!restricted.text().contains(secret));
    for request in &sent {
        assert!(!String::from_utf8_lossy(&request.body).contains(secret));
    }
}

#[test]
fn ops_5_6_forwarding_sends_otlp_logs_of_aud_8_7_to_its_own_endpoint_apart_from_telemetry() {
    let general = Receiver::start(Behavior::Answering);
    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&general.endpoint), Duration::from_secs(2));
    let (store, time) = (Memory::default(), Time::new());
    let log = tracing::dispatcher::with_default(telemetry.dispatch(), || {
        crate::telemetry::tests::emit_a_request();
        run(async {
            let log = started_log(&store, &time, 6).await;
            log.record(&rejection(1)).await.unwrap();
            let (_, task) = forwarding(&log, &receiver, &time);
            eventually(|| accepted(&receiver).len() == 2).await;
            task.abort();
            log
        })
    });
    telemetry.flush();
    assert!(
        !general.on(LOGS_PATH).is_empty(),
        "the telemetry has its own logs"
    );
    let forwarded = receiver.received();
    assert!(forwarded.iter().all(|request| request.path == LOGS_PATH));
    assert!(
        forwarded
            .iter()
            .all(|request| request.content_type == "application/x-protobuf")
    );
    let sent = accepted(&receiver);
    for (seq, sent) in (1..).zip(&sent) {
        assert_eq!(sent.event_name, "accipiter.audit.record");
        let record = stored_record(&store, &log, seq);
        assert_eq!(Some(sent.body.clone()), search_json(&record));
    }
    for request in general.received() {
        let body = String::from_utf8_lossy(&request.body);
        assert!(!body.contains("accipiter.audit.record"), "{}", request.path);
    }
    for request in &forwarded {
        let body = String::from_utf8_lossy(&request.body);
        assert!(!body.contains("ACC_INTERNAL"), "no item of the telemetry");
    }
}

#[test]
fn aud_8_9_ops_5_7_case_9_and_12_the_receiver_stops_for_ten_minutes_and_accipiter_keeps_serving() {
    let receiver = Receiver::start(Behavior::Answering);
    run(async {
        let (store, time) = (Memory::default(), Time::new());
        let log = started_log(&store, &time, 5).await;
        let (status, task) = forwarding(&log, &receiver, &time);
        eventually(|| accepted(&receiver).len() == 1).await;
        receiver.switch(Behavior::Refusing);
        log.record(&rejection(1)).await.unwrap();
        eventually(|| time.next_deadline() == Some(Duration::from_secs(1))).await;
        // The retries fall at 1, 3, 7, 15, 31, 63, 123, 183, 243, 303, ..., 543 and 603 s; the
        // receiver is back at 600 s.
        while time.next_deadline() < Some(Duration::from_secs(600)) {
            assert_eq!(
                status.alarm_open(),
                time.elapsed() >= Duration::from_secs(300)
            );
            log.record(&rejection(2)).await.unwrap();
            let before = time.elapsed();
            time.advance_to_next();
            let confirming = before + Duration::from_millis(CONFIRM_TIMEOUT_MS);
            let retrying = |next: Duration| next > before && next != confirming;
            eventually(|| time.next_deadline().is_some_and(retrying)).await;
        }
        assert_eq!(time.elapsed(), Duration::from_secs(543));
        assert!(status.alarm_open());
        assert_eq!(identities(&receiver), own(&log, 1..=1));
        receiver.switch(Behavior::Answering);
        time.advance_to_next();
        // Two more records than were asked: the opening of the alarm at 303 s and its closing.
        eventually(|| accepted(&receiver).len() == 18).await;
        assert_eq!(time.elapsed(), Duration::from_secs(603));
        assert_eq!(identities(&receiver), own(&log, 1..=18));
        assert!(!status.alarm_open());
        let alarms: Vec<Value> = accepted(&receiver)
            .iter()
            .map(|log| serde_json::from_str::<Value>(&log.body).unwrap())
            .filter(|record| record["asked"]["action"] == "alarm")
            .map(|record| json!([record["asked"]["target"], record["outcome"]]))
            .collect();
        let expected = [
            json!(["audit_forward_failed", {"status": "ok", "alarm": "open"}]),
            json!(["audit_forward_failed", {"status": "ok", "alarm": "closed"}]),
        ];
        assert_eq!(alarms, expected);
        task.abort();
    });
}

#[test]
fn aud_8_8_case_13_a_restart_loses_no_record() {
    let receiver = Receiver::start(Behavior::Answering);
    run(async {
        let (store, time) = (Memory::default(), Time::new());
        let before = started_log(&store, &time, 6).await;
        let (_, first) = forwarding(&before, &receiver, &time);
        eventually(|| accepted(&receiver).len() == 1).await;
        receiver.switch(Behavior::Refusing);
        before.record(&rejection(1)).await.unwrap();
        before.record(&rejection(2)).await.unwrap();
        eventually(|| time.next_deadline().is_some()).await;
        first.abort();
        receiver.switch(Behavior::Answering);
        let after = started_log(&store, &time, 7).await;
        assert_ne!(after.chain_id(), before.chain_id());
        let (_, second) = forwarding(&after, &receiver, &time);
        eventually(|| accepted(&receiver).len() == 4).await;
        second.abort();
        let mut expected = own(&before, 1..=3);
        expected.extend(own(&after, 1..=1));
        assert_eq!(identities(&receiver), expected);
        let cursor = format!("audit-forward/{}.json", before.chain_id());
        let cursor: Value = serde_json::from_slice(&store.get(&cursor).unwrap()).unwrap();
        assert_eq!(cursor["seq"], 3);
    });
}
