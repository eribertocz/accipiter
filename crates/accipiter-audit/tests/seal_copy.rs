//! The copy of the seals outside the computer, with in-memory places and the clock of the
//! ports (OPS-2.12; test cases 16 and 17 of `storage.md` and 21 of `reading-and-expiry.md`).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_audit::{SealFollower, SealRound};
use accipiter_ports::{
    AuditReader, Discrepancy, DiscrepancyKind, ObjectKey, SeededRandomness, Verification,
};
use common::reading::{publish_key, reader, test_day};
use common::seals::{Places, Replica, action};
use common::{MemoryStore, Shared, Time, block_on};

type Follower = SealFollower<Shared, Time, Time, Shared, Shared>;

struct Bench {
    places: Places,
    copy: Arc<MemoryStore>,
    replica: Replica,
    follower: Follower,
}

fn bench() -> Bench {
    let places = Places::new();
    let copy = Arc::new(MemoryStore::default());
    let replica = block_on(places.replica(7));
    let follower = replica.log.seal_follower(
        places.seals_store(),
        Some(Shared(Arc::clone(&copy), Time(Arc::clone(&places.time)))),
        Vec::new(),
        Arc::new(SeededRandomness::new(11)),
    );
    Bench {
        places,
        copy,
        replica,
        follower,
    }
}

impl Bench {
    fn seal_and_follow(&self) -> bool {
        self.places.advance(Duration::from_secs(60));
        block_on(async {
            assert!(matches!(
                self.replica.sealer.tick().await,
                Ok(SealRound::Stored(_))
            ));
            self.follower.round().await.copy_complete
        })
    }

    fn copied(&self) -> Vec<(String, Vec<u8>)> {
        self.copy
            .stored()
            .into_iter()
            .map(|(key, bytes)| (key.as_str().to_owned(), bytes))
            .collect()
    }

    fn alarm_records(&self) -> Vec<String> {
        self.places
            .chain(&self.replica.chain_id())
            .iter()
            .filter(|record| action(record) == Some("alarm"))
            .map(|record| {
                format!(
                    "{} {}",
                    record["asked"]["target"].as_str().unwrap(),
                    record["outcome"]["alarm"].as_str().unwrap()
                )
            })
            .collect()
    }

    fn verify(&self, interval: Duration) -> Verification {
        block_on(async {
            publish_key(&self.places).await;
            let (reading, _) = reader(&self.places);
            let reading = reading.with_sources(
                Some(Shared(
                    Arc::clone(&self.copy),
                    Time(Arc::clone(&self.places.time)),
                )),
                Arc::new(Time(Arc::clone(&self.places.time))),
                interval,
                Vec::new(),
            );
            reading.verify(&test_day()).await.unwrap()
        })
    }

    fn remove_seal(&self, number: u64) {
        let key = ObjectKey::new(&format!("seals/{number:020}.json")).unwrap();
        self.places.seals.objects.lock().unwrap().remove(&key);
    }
}

fn seal(kind: DiscrepancyKind, seal_seq: u64) -> Discrepancy {
    Discrepancy::Seal { kind, seal_seq }
}

#[test]
fn ops_2_12_each_seal_is_copied_with_the_same_bytes_and_name() {
    let bench = bench();
    assert!(bench.seal_and_follow());
    assert!(bench.seal_and_follow());
    let seals: Vec<_> = bench
        .places
        .seals()
        .into_iter()
        .filter(|(key, _)| key.starts_with("seals/"))
        .collect();
    assert_eq!(bench.copied(), seals);
    assert_eq!(bench.copied().len(), 2);
    let verification = bench.verify(Duration::from_secs(60));
    assert_eq!(verification.discrepancy, None);
}

#[test]
fn ops_2_12_test_case_17_the_copy_place_down_for_ten_minutes() {
    let bench = bench();
    bench.copy.down.store(true, Ordering::SeqCst);
    for _ in 0..10 {
        assert!(!bench.seal_and_follow());
        assert!(bench.replica.log.is_ready(), "serving and sealing continue");
    }
    assert_eq!(block_on(bench.follower.alarms_open()), (true, false));
    assert_eq!(bench.alarm_records(), ["seal_copy_failed open"]);
    bench.copy.down.store(false, Ordering::SeqCst);
    assert!(bench.seal_and_follow());
    assert_eq!(bench.copied().len(), 11, "every missing seal is copied");
    assert_eq!(block_on(bench.follower.alarms_open()), (false, false));
    assert_eq!(
        bench.alarm_records(),
        ["seal_copy_failed open", "seal_copy_failed closed"]
    );
}

#[test]
fn ops_2_12_test_case_16_a_deleted_seal_is_reported_and_read_from_the_copy() {
    let bench = bench();
    for _ in 0..3 {
        bench.seal_and_follow();
    }
    bench.places.advance(Duration::from_secs(120));
    bench.remove_seal(2);
    let verification = bench.verify(Duration::from_secs(60));
    assert_eq!(
        verification.discrepancy,
        Some(seal(DiscrepancyKind::SealCopyMissing, 2)),
        "not seal_chaining: seal 3 still chains to seal 2, read from the copy"
    );
}

#[test]
fn ops_2_12_test_case_21_a_byte_changed_in_the_copy() {
    let bench = bench();
    for _ in 0..3 {
        bench.seal_and_follow();
    }
    let key = ObjectKey::new("seals/00000000000000000002.json").unwrap();
    {
        let mut objects = bench.copy.objects.lock().unwrap();
        let bytes = objects.get_mut(&key).unwrap();
        bytes[10] ^= 0x01;
    }
    let verification = bench.verify(Duration::from_secs(60));
    assert_eq!(
        verification.discrepancy,
        Some(seal(DiscrepancyKind::SealCopyMismatch, 2))
    );
}

#[test]
fn ops_2_12_a_missing_copy_younger_than_one_interval_is_not_a_failure() {
    let bench = bench();
    bench.copy.down.store(true, Ordering::SeqCst);
    bench.seal_and_follow();
    bench.copy.down.store(false, Ordering::SeqCst);
    assert_eq!(bench.verify(Duration::from_secs(60)).discrepancy, None);
    bench.places.advance(Duration::from_secs(61));
    assert_eq!(
        bench.verify(Duration::from_secs(60)).discrepancy,
        Some(seal(DiscrepancyKind::SealCopyMissing, 1))
    );
}
