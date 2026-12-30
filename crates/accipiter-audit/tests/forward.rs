//! Forwarding the audit log to the security system, against a test destination whose answers
//! the test controls, by the test clock (AUD-8.6, AUD-8.8, AUD-8.9; test cases 9, 12 and 13 of
//! `reading-and-expiry.md`).

#![cfg(test)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_audit::{
    AuditDestination, BatchRefused, ConfirmedRecord, ForwardSettings, ForwardStatus, GroupCommit,
    search_json,
};
use accipiter_ports::{ObjectKey, PortFuture};
use common::raw::{RawChain, request_end};
use common::{Bench, TestLog, bench, block_on, group_records, replica_log, settle, start};
use serde_json::Value;
use tokio::task::JoinHandle;

/// A security system that keeps every batch it accepts, and that the test can take down.
#[derive(Clone, Default)]
struct Receiver {
    batches: Arc<Mutex<Vec<Vec<ConfirmedRecord>>>>,
    down: Arc<AtomicBool>,
}

impl Receiver {
    fn batches(&self) -> Vec<Vec<ConfirmedRecord>> {
        self.batches.lock().unwrap().clone()
    }

    /// Every accepted record, as (`chain_id`, `seq`), in the order received.
    fn received(&self) -> Vec<(String, u64)> {
        self.batches()
            .into_iter()
            .flatten()
            .map(|record| (record.chain_id, record.seq.get()))
            .collect()
    }

    fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }
}

impl AuditDestination for Receiver {
    fn send<'a>(
        &'a self,
        batch: &'a [ConfirmedRecord],
    ) -> PortFuture<'a, Result<(), BatchRefused>> {
        let answer = if self.down.load(Ordering::SeqCst) {
            Err(BatchRefused)
        } else {
            self.batches.lock().unwrap().push(batch.to_vec());
            Ok(())
        };
        Box::pin(std::future::ready(answer))
    }
}

fn immediate() -> Bench {
    bench(GroupCommit::new(0, 256, 2_000).unwrap())
}

/// Runs the forwarder of `log` to `receiver` on a task of its own.
fn forwarding(
    log: &TestLog,
    receiver: &Receiver,
    batch_max_records: usize,
) -> (ForwardStatus, JoinHandle<()>) {
    let settings = ForwardSettings::new(batch_max_records.try_into().unwrap());
    let forwarder = log.forwarder(receiver.clone(), settings);
    let status = forwarder.status();
    (status, tokio::spawn(forwarder.run()))
}

async fn record(log: &TestLog, count: u16) {
    for number in 0..count {
        log.record(&start(number)).await.unwrap();
    }
}

/// Moves the test clock forward by `seconds`, one second at a time.
async fn advance(bench: &Bench, seconds: u64) {
    for _ in 0..seconds {
        bench.time.advance(Duration::from_secs(1));
        settle().await;
    }
}

fn cursor(bench: &Bench, log: &TestLog) -> Value {
    let key = ObjectKey::new(&format!("audit-forward/{}.json", log.chain_id())).unwrap();
    let bytes = bench
        .store
        .objects
        .lock()
        .unwrap()
        .get(&key)
        .unwrap()
        .clone();
    serde_json::from_slice(&bytes).unwrap()
}

fn own(log: &TestLog, seqs: std::ops::RangeInclusive<u64>) -> Vec<(String, u64)> {
    seqs.map(|seq| (log.chain_id().to_string(), seq)).collect()
}

#[test]
fn aud_8_8_records_leave_in_order_in_batches_and_the_cursor_follows() {
    block_on(async {
        let bench = immediate();
        let receiver = Receiver::default();
        record(&bench.log, 4).await;
        let (_, task) = forwarding(&bench.log, &receiver, 2);
        settle().await;
        let sizes: Vec<usize> = receiver.batches().iter().map(Vec::len).collect();
        assert_eq!(sizes, [2, 2, 1]);
        assert_eq!(receiver.received(), own(&bench.log, 1..=5));
        assert_eq!(cursor(&bench, &bench.log)["seq"], 5);
        record(&bench.log, 1).await;
        settle().await;
        assert_eq!(receiver.received(), own(&bench.log, 1..=6));
        assert_eq!(cursor(&bench, &bench.log)["seq"], 6);
        task.abort();
    });
}

#[test]
fn aud_8_7_each_record_leaves_with_its_search_json_and_never_its_sealed_part() {
    block_on(async {
        let bench = immediate();
        let receiver = Receiver::default();
        record(&bench.log, 1).await;
        let (_, task) = forwarding(&bench.log, &receiver, 512);
        settle().await;
        let stored: Vec<_> = bench
            .store
            .stored()
            .into_iter()
            .filter(|(key, _)| key.as_str().starts_with("audit/"))
            .flat_map(|(_, bytes)| group_records(&bytes))
            .collect();
        let sent: Vec<ConfirmedRecord> = receiver.batches().concat();
        assert_eq!(sent.len(), stored.len());
        for (record, sent) in stored.iter().zip(&sent) {
            assert_eq!(Some(sent.search_json.clone()), search_json(record));
            assert_eq!(record["hash"], sent.hash.as_str());
            assert_eq!(record["kind"], sent.category.as_str());
            assert!(!sent.search_json.contains("sealed"));
        }
        assert_eq!(sent[1].category, "request");
        task.abort();
    });
}

#[test]
fn aud_8_6_case_9_the_security_system_is_down_and_accipiter_keeps_serving() {
    block_on(async {
        let bench = immediate();
        let receiver = Receiver::default();
        receiver.set_down(true);
        let (status, task) = forwarding(&bench.log, &receiver, 512);
        settle().await;
        record(&bench.log, 3).await;
        advance(&bench, 400).await;
        record(&bench.log, 3).await;
        assert!(bench.log.is_ready());
        assert_eq!(receiver.received(), Vec::new());
        assert!(status.alarm_open());
        task.abort();
    });
}

#[test]
fn ops_5_7_aud_8_9_case_12_the_receiver_stops_for_ten_minutes_then_returns() {
    block_on(async {
        let bench = immediate();
        let receiver = Receiver::default();
        record(&bench.log, 2).await;
        let (status, task) = forwarding(&bench.log, &receiver, 512);
        settle().await;
        assert_eq!(receiver.received(), own(&bench.log, 1..=3));
        receiver.set_down(true);
        record(&bench.log, 1).await;
        settle().await;
        // The first failure is at 0 s; the retries follow at 1, 3, 7, 15, 31, 63, 123, 183, 243
        // and 303 s: the first one past 5 minutes opens the alarm.
        advance(&bench, 302).await;
        assert!(!status.alarm_open());
        advance(&bench, 1).await;
        assert!(status.alarm_open());
        record(&bench.log, 2).await;
        advance(&bench, 297).await;
        assert_eq!(receiver.received(), own(&bench.log, 1..=3));
        receiver.set_down(false);
        // The receiver is back at 600 s; the next retry, at 603 s, sends everything.
        advance(&bench, 2).await;
        assert!(status.alarm_open());
        advance(&bench, 1).await;
        // Seq 5 records the opening and seq 8 the closing, which leaves in the next round.
        assert_eq!(receiver.received(), own(&bench.log, 1..=8));
        assert!(!status.alarm_open());
        assert!(bench.log.is_ready());
        let sent: Vec<ConfirmedRecord> = receiver.batches().concat();
        for (record, state) in [(&sent[4], "open"), (&sent[7], "closed")] {
            let record: Value = serde_json::from_str(&record.search_json).unwrap();
            assert_eq!(record["kind"], "system");
            let asked = serde_json::json!({"action": "alarm", "target": "audit_forward_failed"});
            assert_eq!(record["asked"], asked);
            assert_eq!(
                record["outcome"],
                serde_json::json!({"status": "ok", "alarm": state})
            );
        }
        task.abort();
    });
}

#[test]
fn aud_8_8_case_13_a_restart_loses_no_record_and_sends_again_with_the_same_identity() {
    block_on(async {
        let bench = immediate();
        let receiver = Receiver::default();
        record(&bench.log, 2).await;
        let (_, first) = forwarding(&bench.log, &receiver, 512);
        settle().await;
        receiver.set_down(true);
        record(&bench.log, 3).await;
        settle().await;
        first.abort();
        settle().await;
        receiver.set_down(false);
        bench.time.advance(Duration::from_secs(5));
        let after = replica_log(&bench.store, &bench.time, 8);
        assert_ne!(after.chain_id(), bench.log.chain_id());
        after.start().await.unwrap();
        let (_, second) = forwarding(&after, &receiver, 512);
        settle().await;
        let mut expected = own(&bench.log, 1..=6);
        expected.extend(own(&after, 1..=1));
        assert_eq!(receiver.received(), expected);
        assert_eq!(cursor(&bench, &bench.log)["seq"], 6);
        second.abort();
    });
}

const OLD: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000001";
const EARLIER: &str = "0193a1b2-7c3d-7e4f-8a5b-000000000002";

/// A chain of an earlier start with three records, whose object at `unreadable`, if any, is one
/// record outside an array, as 0.4.0 wrote them.
fn earlier_chain(bench: &Bench, chain_id: &str, unreadable: Option<usize>) -> RawChain {
    let mut chain = RawChain::new(chain_id);
    for number in 1..=3 {
        let body = request_end(number, "someone", "api", "ok");
        chain.push("2026-11-27T10:00:00.000000Z", body);
    }
    chain.write_groups(&bench.store, &[1; 3]);
    if let Some(index) = unreadable {
        chain.write_outside_an_array(&bench.store, index);
    }
    chain
}

fn of(chain_id: &str, seqs: std::ops::RangeInclusive<u64>) -> Vec<(String, u64)> {
    seqs.map(|seq| (chain_id.to_owned(), seq)).collect()
}

#[test]
fn aud_8_8_a_chain_that_cannot_be_read_does_not_stop_the_others() {
    block_on(async {
        let bench = immediate();
        let receiver = Receiver::default();
        earlier_chain(&bench, OLD, Some(1));
        earlier_chain(&bench, EARLIER, None);
        record(&bench.log, 1).await;
        let (status, task) = forwarding(&bench.log, &receiver, 512);
        settle().await;
        let mut expected = of(OLD, 1..=1);
        expected.extend(of(EARLIER, 1..=3));
        expected.extend(own(&bench.log, 1..=2));
        assert_eq!(receiver.received(), expected);
        advance(&bench, 100).await;
        record(&bench.log, 1).await;
        settle().await;
        expected.extend(own(&bench.log, 3..=3));
        assert_eq!(receiver.received(), expected);
        assert!(!status.alarm_open());
        task.abort();
    });
}

#[test]
fn aud_8_8_the_alarm_stays_open_while_a_chain_waits_and_closes_once_it_reads() {
    block_on(async {
        let bench = immediate();
        let receiver = Receiver::default();
        let chain = earlier_chain(&bench, OLD, Some(1));
        let (status, task) = forwarding(&bench.log, &receiver, 512);
        settle().await;
        // The others are sent all along: only the chain that waits keeps the failure going.
        for _ in 0..31 {
            record(&bench.log, 1).await;
            advance(&bench, 10).await;
        }
        assert!(status.alarm_open());
        for _ in 0..12 {
            record(&bench.log, 1).await;
            advance(&bench, 10).await;
            assert!(status.alarm_open());
        }
        assert_eq!(alarms(&receiver), ["open"]);
        chain.write_groups(&bench.store, &[1; 3]);
        advance(&bench, 60).await;
        assert!(!status.alarm_open());
        assert_eq!(alarms(&receiver), ["open", "closed"]);
        let old: Vec<_> = receiver.received();
        let old: Vec<_> = old.into_iter().filter(|(id, _)| id == OLD).collect();
        assert_eq!(old, of(OLD, 1..=3));
        task.abort();
    });
}

/// The changes of the alarm that the receiver accepted, in order.
fn alarms(receiver: &Receiver) -> Vec<String> {
    let records = receiver.batches().concat();
    let changes = records.iter().filter_map(|record| {
        let record: Value = serde_json::from_str(&record.search_json).unwrap();
        record["outcome"]["alarm"].as_str().map(str::to_owned)
    });
    changes.collect()
}
