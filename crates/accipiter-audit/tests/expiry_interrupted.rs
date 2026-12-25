//! An expiry interrupted at each of its steps (AUD-9.9, test case 17 of `reading-and-expiry.md`),
//! and the seals it reads (AUD-9.9a), over in-memory places that fail or take notes.

#![cfg(test)]

mod common;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use accipiter_audit::{ExpirySeals, SealKey, publish_seal_key};
use accipiter_ports::{
    AuditError, AuditEvent, AuditTrail, ConditionalWrite, DurableExpiryStore, ObjectEntry,
    ObjectKey, ObjectStore, PortFuture, RecordPosition, StoreError, StoredObject, Version,
};
use common::expiring::{
    CHAIN, DAYS, OTHER, chain_of_three_days, check, expiry_over, keys, summary_key, verify,
    write_seals,
};
use common::raw::RawChain;
use common::reading::{expiry_seals, publish_key};
use common::seals::{Places, Replica, action, pkcs8};
use common::{Shared, block_on};
use serde_json::json;

/// A place that fails at one of its writes or deletes, counted from 0, before doing it or after.
struct FailsAt {
    place: Shared,
    at: usize,
    after: bool,
    done: Arc<AtomicUsize>,
}

impl FailsAt {
    /// Whether this write or delete is the one that fails.
    fn fails(&self) -> bool {
        self.done.fetch_add(1, Ordering::SeqCst) == self.at
    }

    async fn run<T>(
        &self,
        work: impl Future<Output = Result<T, StoreError>>,
    ) -> Result<T, StoreError> {
        let fails = self.fails();
        if fails && !self.after {
            return Err(StoreError::Unavailable);
        }
        let done = work.await;
        if fails {
            Err(StoreError::Unavailable)
        } else {
            done
        }
    }
}

impl ObjectStore for FailsAt {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.run(self.place.create(key, bytes)).await
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        self.run(self.place.update(key, bytes, expected)).await
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        self.place.read(key).await
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        self.place.list(prefix).await
    }
}

impl DurableExpiryStore for FailsAt {
    async fn delete(&self, key: &ObjectKey) -> Result<(), StoreError> {
        self.run(self.place.delete(key)).await
    }
}

/// The audit log of a replica, which refuses its first record when `refuses`.
struct RefusesOnce {
    log: Arc<dyn AuditTrail>,
    refuses: AtomicBool,
}

impl AuditTrail for RefusesOnce {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        if self.refuses.swap(false, Ordering::SeqCst) {
            return Box::pin(std::future::ready(Err(AuditError::Unavailable)));
        }
        self.log.record(event)
    }
}

/// The state every expiry of the two chains ends in.
fn assert_ended_well(places: &Places, replica: &Replica, when: &str) {
    for chain_id in [CHAIN, OTHER] {
        let groups = keys(places, &format!("audit/{chain_id}/"));
        assert_eq!(groups.len(), 2, "{when}");
        let summaries = keys(places, &format!("audit-summaries/{chain_id}/"));
        let expected = DAYS[..2].iter().map(|day| summary_key(chain_id, day));
        let expected: Vec<String> = expected.map(|key| key.as_str().to_owned()).collect();
        assert_eq!(summaries, expected, "{when}");
    }
    let left = keys(places, "audit-keys/");
    assert!(!left.iter().any(|key| key.contains(DAYS[0])), "{when}");
    assert!(!left.iter().any(|key| key.contains(DAYS[1])), "{when}");
    let recorded: BTreeSet<String> = places
        .chain(&replica.chain_id())
        .iter()
        .filter(|record| action(record) == Some("audit_expired"))
        .flat_map(|record| record["asked"]["periods"].as_array().unwrap().clone())
        .map(|day| day.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        recorded,
        BTreeSet::from([DAYS[0], DAYS[1]].map(str::to_owned))
    );
    assert_eq!(verify(places).discrepancy, None, "{when}");
}

/// Runs an expiry interrupted at its write or delete `at`, then the next check; whether it was.
fn interrupted_at(at: usize, after: bool) -> bool {
    let places = Places::new();
    chain_of_three_days(&places, CHAIN);
    chain_of_three_days(&places, OTHER);
    let replica = block_on(places.replica(7));
    let done = Arc::new(AtomicUsize::new(0));
    let place = FailsAt {
        place: places.durable_store(),
        at,
        after,
        done: Arc::clone(&done),
    };
    let (expiry, _) = expiry_over(
        &places,
        place,
        expiry_seals(&places),
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
    );
    let interrupted = block_on(expiry.check()).is_err();
    assert_eq!(interrupted, done.load(Ordering::SeqCst) > at);
    let (_, alarms) = check(&places, &replica);
    let when = format!("at {at}, after: {after}");
    assert!(!alarms.contains(&"audit_integrity_broken"), "{when}");
    assert_ended_well(&places, &replica, &when);
    interrupted
}

#[test]
fn aud_9_9_test_case_17_an_expiry_interrupted_at_any_step_ends_well_at_the_next_check() {
    for after in [false, true] {
        let steps = (0..100).take_while(|at| interrupted_at(*at, after)).count();
        assert!(steps >= 18, "every write and delete of both days: {steps}");
    }
}

#[test]
fn aud_9_9_an_expiry_interrupted_at_its_record_ends_well_at_the_next_check() {
    let places = Places::new();
    chain_of_three_days(&places, CHAIN);
    chain_of_three_days(&places, OTHER);
    let replica = block_on(places.replica(7));
    let trail = RefusesOnce {
        log: Arc::clone(&replica.log) as _,
        refuses: AtomicBool::new(true),
    };
    let (expiry, alarms) = expiry_over(
        &places,
        places.durable_store(),
        expiry_seals(&places),
        Arc::new(trail),
        replica.chain_id(),
    );
    assert!(block_on(expiry.check()).is_err());
    assert_eq!(block_on(expiry.check()).unwrap().removed.len(), 2);
    assert!(!alarms.reported().contains(&"audit_integrity_broken"));
    assert_ended_well(&places, &replica, "at the record");
}

/// A seals place that notes the number of every seal read.
struct Noted {
    place: Shared,
    read: Arc<Mutex<BTreeSet<usize>>>,
}

impl ObjectStore for Noted {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.place.create(key, bytes).await
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        self.place.update(key, bytes, expected).await
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        if let Some(name) = key.as_str().strip_prefix("seals/") {
            let number = name.trim_end_matches(".json").parse().unwrap();
            self.read.lock().unwrap().insert(number);
        }
        self.place.read(key).await
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        self.place.list(prefix).await
    }
}

#[test]
fn aud_9_9a_the_expiry_reads_only_the_seals_of_the_days_it_removes() {
    let places = Places::new();
    // Its identifier holds the instant of its first record, as that of a replica does.
    let chain = chain_of_three_days(&places, "01a21225-d900-7e4f-8a5b-6c7d8e9f0a01");
    let mut long = RawChain::new(OTHER);
    let time = |index: u64| {
        let (day, hour) = (1 + index / 24, index % 24);
        format!("2026-11-{day:02}T{hour:02}:30:00.000000Z")
    };
    // One record and one seal each hour from 2026-11-01 to 2026-11-24, all of one record that
    // expired long ago, then the seals of the three days, then a hundred of the last day.
    long.push(&time(0), json!({ "kind": "other" }));
    let times: Vec<String> = (0..576).map(time).collect();
    let mut seals: Vec<(&str, usize, u64)> =
        times.iter().map(|time| (time.as_str(), 1, 1)).collect();
    seals.push(("2026-11-25T10:01:00.000000Z", 0, 2));
    seals.push(("2026-11-26T10:01:00.000000Z", 0, 4));
    seals.extend([("2026-11-27T10:01:00.000000Z", 0, 6); 100]);
    write_seals(&places, 9, &[&chain, &long], &seals);
    block_on(publish_key(&places));
    let replica = block_on(places.replica(7));
    let read = Arc::new(Mutex::new(BTreeSet::new()));
    let seals = ExpirySeals {
        place: Noted {
            place: places.seals_store(),
            read: Arc::clone(&read),
        },
        key: expiry_seals(&places).key,
    };
    let (expiry, alarms) = expiry_over(
        &places,
        places.durable_store(),
        seals,
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
    );
    assert_eq!(block_on(expiry.check()).unwrap().removed.len(), 2);
    assert_eq!(alarms.reported().len(), 0);
    {
        let mut read = read.lock().unwrap();
        assert!(read.contains(&577) && read.contains(&578));
        assert!(read.len() < 30, "{} of 678 seals read", read.len());
        read.clear();
    }
    block_on(expiry.check()).unwrap();
    assert_eq!(read.lock().unwrap().len(), 0, "no day to remove, no seal");
}

/// A durable place whose chain [`CHAIN`] goes on: right after its groups are listed for the second
/// time, which is when the first day is verified, another replica adds a record and seals it with
/// a new key.
struct GoesOn {
    places: Arc<Places>,
    chain: Mutex<RawChain>,
    listed: AtomicUsize,
}

impl GoesOn {
    async fn add_a_sealed_record(&self) {
        {
            let mut chain = self.chain.lock().unwrap();
            chain.push("2026-11-28T09:00:00.000000Z", json!({ "kind": "other" }));
            chain.write_singles(&self.places.durable, 6..7);
            let seal = [("2026-11-28T09:01:00.000000Z", 0, 7)];
            write_seals(&self.places, 3, &[&chain], &seal);
        }
        let key = SealKey::from_pkcs8(&pkcs8(3)).unwrap();
        let place = self.places.seals_store();
        publish_seal_key(&place, &key).await.unwrap();
    }
}

impl ObjectStore for GoesOn {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.places.durable_store().create(key, bytes).await
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        let place = self.places.durable_store();
        place.update(key, bytes, expected).await
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        self.places.durable_store().read(key).await
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        let listed = self.places.durable_store().list(prefix).await;
        let groups = prefix.is_some_and(|prefix| prefix.as_str() == "audit");
        if groups && self.listed.fetch_add(1, Ordering::SeqCst) == 1 {
            self.add_a_sealed_record().await;
        }
        listed
    }
}

impl DurableExpiryStore for GoesOn {
    async fn delete(&self, key: &ObjectKey) -> Result<(), StoreError> {
        self.places.durable_store().delete(key).await
    }
}

#[test]
fn aud_9_9a_a_record_sealed_while_the_chains_are_read_is_not_a_missing_one() {
    let places = Arc::new(Places::new());
    let chain = chain_of_three_days(&places, CHAIN);
    let replica = block_on(places.replica(7));
    let place = GoesOn {
        places: Arc::clone(&places),
        chain: Mutex::new(chain),
        listed: AtomicUsize::new(0),
    };
    let (expiry, alarms) = expiry_over(
        &places,
        place,
        expiry_seals(&places),
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
    );
    assert_eq!(block_on(expiry.check()).unwrap().removed.len(), 2);
    assert_eq!(alarms.reported(), Vec::<&str>::new());
    let left = keys(&places, &format!("audit/{CHAIN}/")).len();
    assert_eq!(left, 3, "those of the last day and the one added meanwhile");
}
