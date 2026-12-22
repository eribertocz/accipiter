//! Group commit of the audit log, against a store whose write delay and failures the test
//! controls, by the test clock (AUD-6.3, AUD-6.5, AUD-6.6; test cases 7 to 12 of
//! `chain-and-seals.md`).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_audit::{AuditError, ChainReadFailure, GroupCommit, read_chain};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ObjectKey, ObjectStore, RecordPosition};
use common::{
    Bench, Shared, TestTime, Time, bench, block_on, check_chain, group_records, group_sizes,
    request_id, settle, start,
};
use serde_json::Value;
use tokio::task::JoinHandle;

/// What a request got, and how long after it joined its group.
type Answer = (Result<RecordPosition, AuditError>, Duration);

/// Records the start record of request `number`, from now.
fn spawn_record(bench: &Bench, number: u16) -> JoinHandle<Answer> {
    let log = Arc::clone(&bench.log);
    let time = Arc::clone(&bench.time);
    let joined = time.elapsed();
    tokio::spawn(async move {
        let answer = log.record(&start(number)).await;
        (answer, time.elapsed().saturating_sub(joined))
    })
}

/// Moves the test clock forward by `total`, one millisecond at a time, letting every task run
/// after each step.
async fn advance(time: &TestTime, total: Duration) {
    let step = Duration::from_millis(1);
    let mut moved = Duration::ZERO;
    while moved < total {
        time.advance(step);
        settle().await;
        moved += step;
    }
}

/// Writes the start-up record, the first of the chain, past the delay of its group.
async fn started(bench: &Bench) {
    let log = Arc::clone(&bench.log);
    let starting = tokio::spawn(async move { log.start().await });
    settle().await;
    advance(&bench.time, GroupCommit::default().delay()).await;
    starting.await.unwrap().unwrap();
}

/// Starts the chain and puts one write in flight, with the store taking `delay` per write.
async fn one_write_in_flight(bench: &Bench, delay: Duration) -> JoinHandle<Answer> {
    started(bench).await;
    bench.store.slow_down(delay);
    let in_flight = spawn_record(bench, 0);
    settle().await;
    advance(&bench.time, GroupCommit::default().delay()).await;
    assert_eq!(
        bench.store.creates.load(Ordering::SeqCst),
        2,
        "one write in flight"
    );
    in_flight
}

async fn answers(tasks: Vec<JoinHandle<Answer>>) -> Vec<Answer> {
    let mut answers = Vec::new();
    for task in tasks {
        answers.push(task.await.unwrap());
    }
    answers
}

#[test]
fn aud_6_3_one_hundred_simultaneous_requests_take_at_most_two_writes_after_the_one_in_flight() {
    let bench = bench(GroupCommit::default());
    let delay = Duration::from_millis(100);
    let answers = block_on(async {
        let in_flight = one_write_in_flight(&bench, delay).await;
        let tasks = (1..=100)
            .map(|number| spawn_record(&bench, number))
            .collect();
        settle().await;
        advance(&bench.time, Duration::from_millis(300)).await;
        assert!(in_flight.await.unwrap().0.is_ok());
        answers(tasks).await
    });
    assert_eq!(answers.len(), 100);
    for (answer, waited) in &answers {
        assert!(answer.is_ok());
        assert!(*waited <= Duration::from_millis(300), "waited {waited:?}");
    }
    let creates = bench.store.creates.load(Ordering::SeqCst);
    assert!(creates <= 2 + 2, "{creates} writes");
    let records = check_chain(&bench.store, &bench.log);
    assert_eq!(records.len(), 102);
}

#[test]
fn aud_6_3_aud_6_5_three_hundred_records_make_groups_of_256_and_44_after_the_one_in_flight() {
    let bench = bench(GroupCommit::default());
    let delay = Duration::from_millis(10);
    let answers = block_on(async {
        let in_flight = one_write_in_flight(&bench, delay).await;
        let tasks = (1..=300)
            .map(|number| spawn_record(&bench, number))
            .collect();
        settle().await;
        advance(&bench.time, Duration::from_millis(40)).await;
        assert!(in_flight.await.unwrap().0.is_ok());
        answers(tasks).await
    });
    let seqs: Vec<u64> = answers
        .iter()
        .map(|(answer, _)| answer.as_ref().unwrap().seq.get())
        .collect();
    assert_eq!(
        seqs,
        (3..=302).collect::<Vec<_>>(),
        "in the order they joined"
    );
    assert_eq!(group_sizes(&bench.store), [1, 1, 256, 44]);
    let records = check_chain(&bench.store, &bench.log);
    assert_eq!(records[2]["request_id"], request_id(1).to_string());
    assert_eq!(records[301]["request_id"], request_id(300).to_string());
}

#[test]
fn aud_6_3_records_submitted_with_no_write_in_flight_take_at_most_ceil_n_over_the_maximum() {
    let bench = bench(GroupCommit::default());
    let answers = block_on(async {
        started(&bench).await;
        let before = bench.store.creates.load(Ordering::SeqCst);
        let tasks = (1..=300)
            .map(|number| spawn_record(&bench, number))
            .collect();
        settle().await;
        advance(&bench.time, Duration::from_millis(20)).await;
        let answers = answers(tasks).await;
        let writes = bench.store.creates.load(Ordering::SeqCst) - before;
        assert!(writes <= 300_usize.div_ceil(256), "{writes} writes");
        answers
    });
    assert!(answers.iter().all(|(answer, _)| answer.is_ok()));
    assert!(group_sizes(&bench.store).iter().all(|size| *size <= 256));
}

#[test]
fn aud_6_5_a_failed_group_confirms_none_of_its_records_and_the_next_starts_at_its_position() {
    let bench = bench(GroupCommit::default());
    let answers = block_on(async {
        started(&bench).await;
        bench.store.down.store(true, Ordering::SeqCst);
        let failed = (1..=3).map(|number| spawn_record(&bench, number)).collect();
        settle().await;
        advance(&bench.time, Duration::from_millis(5)).await;
        let failed = answers(failed).await;
        bench.store.down.store(false, Ordering::SeqCst);
        let next = spawn_record(&bench, 4);
        settle().await;
        advance(&bench.time, Duration::from_millis(5)).await;
        (failed, next.await.unwrap())
    });
    let (failed, (next, _)) = answers;
    assert!(
        failed
            .iter()
            .all(|(answer, _)| *answer == Err(AuditError::Unavailable))
    );
    assert_eq!(
        next.unwrap().seq.get(),
        2,
        "the position of the failed group"
    );
    let records = check_chain(&bench.store, &bench.log);
    assert_eq!(records.len(), 2);
    assert_eq!(records[1]["request_id"], request_id(4).to_string());
}

#[test]
fn aud_6_5_after_a_lost_confirmation_the_chain_continues_after_the_earlier_group() {
    let bench = bench(GroupCommit::default());
    let (lost, next) = block_on(async {
        started(&bench).await;
        bench.store.lose_confirmation.store(true, Ordering::SeqCst);
        let lost = (1..=3).map(|number| spawn_record(&bench, number)).collect();
        settle().await;
        advance(&bench.time, Duration::from_millis(5)).await;
        let lost = answers(lost).await;
        let earlier = bench.store.stored();
        let next = spawn_record(&bench, 4);
        settle().await;
        advance(&bench.time, Duration::from_millis(5)).await;
        let next = next.await.unwrap().0;
        for (key, bytes) in earlier {
            assert_eq!(bench.store.objects.lock().unwrap()[&key], bytes, "kept");
        }
        (lost, next)
    });
    assert!(
        lost.iter()
            .all(|(answer, _)| *answer == Err(AuditError::Unavailable))
    );
    assert_eq!(next.unwrap().seq.get(), 5);
    assert_eq!(group_sizes(&bench.store), [1, 3, 1]);
    let records = check_chain(&bench.store, &bench.log);
    assert_eq!(records[4]["request_id"], request_id(4).to_string());
}

/// Rewrites every stored group of `bench` as one object per record, as 0.4.0 wrote them
/// (AUD-3.5).
fn as_single_records(bench: &Bench) {
    let mut objects = bench.store.objects.lock().unwrap();
    let groups = std::mem::take(&mut *objects);
    for bytes in groups.into_values() {
        for record in group_records(&bytes) {
            let seq = record["seq"].as_u64().unwrap();
            let key =
                ObjectKey::new(&format!("audit/{}/{seq:020}.json", bench.log.chain_id())).unwrap();
            let single = canonical_json(&Value::Object(record)).unwrap();
            objects.insert(key, single.into_bytes());
        }
    }
}

#[test]
fn aud_6_5_a_chain_of_single_records_continued_by_groups_reads_back_intact() {
    let earlier = bench(GroupCommit::default());
    block_on(async {
        for number in 1..=3 {
            let task = spawn_record(&earlier, number);
            settle().await;
            advance(&earlier.time, Duration::from_millis(5)).await;
            task.await.unwrap().0.unwrap();
        }
    });
    as_single_records(&earlier);
    assert_eq!(earlier.store.stored().len(), 4, "one object per record");
    let later = bench(GroupCommit::default());
    assert_eq!(later.log.chain_id(), earlier.log.chain_id());
    *later.store.objects.lock().unwrap() = earlier.store.objects.lock().unwrap().clone();
    let records = block_on(async {
        let tasks = (4..=8).map(|number| spawn_record(&later, number)).collect();
        settle().await;
        advance(&later.time, Duration::from_millis(5)).await;
        for (answer, _) in answers(tasks).await {
            answer.unwrap();
        }
        let store = Shared(Arc::clone(&later.store), Time(Arc::clone(&later.time)));
        read_chain(&store, later.log.chain_id()).await
    })
    .unwrap();
    assert_eq!(records.len(), 9);
    for (index, record) in records.iter().enumerate() {
        assert_eq!(record["seq"], index as u64 + 1);
    }
    assert_eq!(records[8]["request_id"], request_id(8).to_string());
    let objects = later.store.stored();
    assert_eq!(objects.len(), 5, "four single records and one group");
    assert_eq!(group_records(&objects[4].1).len(), 5);
}

#[test]
fn aud_6_5_a_record_out_of_place_breaks_the_chain() {
    let bench = bench(GroupCommit::new(0, 256, 2_000).unwrap());
    block_on(bench.log.start()).unwrap();
    let shared = Shared(Arc::clone(&bench.store), Time(Arc::clone(&bench.time)));
    let gap = ObjectKey::new(&format!("audit/{}/{:020}.json", bench.log.chain_id(), 3)).unwrap();
    let first = bench.store.stored()[0].1.clone();
    bench
        .store
        .objects
        .lock()
        .unwrap()
        .insert(gap.clone(), first);
    let failure = block_on(read_chain(&shared, bench.log.chain_id())).unwrap_err();
    assert_eq!(
        failure,
        ChainReadFailure::Broken {
            key: gap.as_str().to_owned()
        }
    );
    assert!(block_on(shared.read(&gap)).unwrap().is_some());
}

#[test]
fn aud_6_6_a_store_that_does_not_answer_answers_each_request_two_seconds_after_it_joined() {
    let bench = bench(GroupCommit::default());
    let (first, second) = block_on(async {
        let first = one_write_in_flight(&bench, Duration::from_secs(10)).await;
        advance(&bench.time, Duration::from_millis(995)).await;
        let second = spawn_record(&bench, 1);
        settle().await;
        advance(&bench.time, Duration::from_millis(3_000)).await;
        assert!(first.is_finished() && second.is_finished());
        assert!(!bench.log.is_ready());
        assert_eq!(bench.store.stored().len(), 1, "the write in flight goes on");
        advance(&bench.time, Duration::from_millis(6_100)).await;
        (first.await.unwrap(), second.await.unwrap())
    });
    assert_eq!(
        first,
        (Err(AuditError::Unavailable), Duration::from_secs(2))
    );
    assert_eq!(
        second,
        (Err(AuditError::Unavailable), Duration::from_secs(2))
    );
    assert_eq!(
        group_sizes(&bench.store),
        [1, 1],
        "the write in flight ended; the record whose request gave up was not written"
    );
    assert!(bench.log.is_ready());
}
