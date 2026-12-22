//! A durable place in memory whose reads wait once, an audit log that keeps its events or
//! refuses them, and a test clock whose waits advance it (CFS-3.11, ENG-4.2).

use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::num::NonZeroU64;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use accipiter_ports::{
    AuditError, AuditEvent, AuditTrail, AuditWait, ConditionalWrite, IssuerChange, ObjectEntry,
    ObjectKey, ObjectStore, PortFuture, RecordPosition, StoreError, StoredObject, TestClock,
    UtcTimestamp, Version,
};
use serde_json::Value;

use super::super::{ClaimTime, ISSUERS_FILE};

/// The objects of the place, each with its version, and the count of writes.
pub(super) type Objects = (BTreeMap<ObjectKey, (Vec<u8>, Version)>, u64);

/// The durable place in memory; a version is the number of the write that made it.
#[derive(Default)]
pub(super) struct Memory(pub(super) Mutex<Objects>);

impl Memory {
    pub(super) fn write(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: Option<&Version>,
    ) -> ConditionalWrite {
        let mut objects = self.0.lock().unwrap();
        let current = objects.0.get(key).map(|(_, version)| version.clone());
        if current.as_ref() != expected {
            return ConditionalWrite::Rejected;
        }
        objects.1 += 1;
        let version = Version::new(Some(objects.1.to_string()), None);
        objects.0.insert(key.clone(), (bytes, version.clone()));
        ConditionalWrite::Written(version)
    }

    pub(super) fn file(&self) -> Value {
        let objects = self.0.lock().unwrap();
        let (bytes, _) = &objects.0[&ObjectKey::new(ISSUERS_FILE).unwrap()];
        serde_json::from_slice(bytes).unwrap()
    }
}

/// A value given after the task yields once.
struct AfterYield<T>(Option<T>, bool);

impl<T: Unpin> Future for AfterYield<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        if self.1 {
            return Poll::Ready(self.0.take().unwrap());
        }
        self.1 = true;
        context.waker().wake_by_ref();
        Poll::Pending
    }
}

impl ObjectStore for Memory {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Ok(self.write(key, bytes, None)))
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Ok(self.write(key, bytes, Some(expected))))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        let objects = self.0.lock().unwrap();
        let found = objects.0.get(key).map(|(bytes, version)| StoredObject {
            bytes: bytes.clone(),
            version: version.clone(),
        });
        AfterYield(Some(Ok(found)), false)
    }

    fn list(
        &self,
        _prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        ready(Ok(Vec::new()))
    }
}

/// An audit log that keeps the events it is given, or refuses them.
#[derive(Default)]
pub(super) struct Audit {
    events: Mutex<Vec<AuditEvent>>,
    pub(super) refuses: AtomicBool,
    seq: AtomicU64,
}

impl Audit {
    pub(super) fn changes(&self) -> Vec<Vec<IssuerChange>> {
        let events = self.events.lock().unwrap();
        events
            .iter()
            .map(|event| match event {
                AuditEvent::IssuersChanged { changes } => changes.clone(),
                other => panic!("not a change of the issuers: {other:?}"),
            })
            .collect()
    }
}

impl AuditTrail for Audit {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        if self.refuses.load(Ordering::SeqCst) {
            return Box::pin(ready(Err(AuditError::Unavailable)));
        }
        self.events.lock().unwrap().push(event.clone());
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 2;
        Box::pin(ready(Ok(RecordPosition {
            chain_id: "chain".to_owned(),
            seq: NonZeroU64::new(seq).unwrap(),
            hash: format!("sha256:{}", "0".repeat(64)),
            recorded_at: UtcTimestamp::from_unix_nanoseconds(0),
        })))
    }
}

/// 2027-01-15T08:00:00Z.
const START: i128 = 1_800_000_000_000_000_000;

/// The test clock, whose waits advance it, and how long they waited in all.
pub(super) struct Time {
    pub(super) clock: TestClock,
    pub(super) waited: Mutex<Duration>,
}

impl Time {
    pub(super) fn new() -> Self {
        Self {
            clock: TestClock::new(UtcTimestamp::from_unix_nanoseconds(START)),
            waited: Mutex::new(Duration::ZERO),
        }
    }

    pub(super) fn claim_time(&self) -> ClaimTime<'_> {
        ClaimTime {
            clock: &self.clock,
            wait: self,
        }
    }
}

impl AuditWait for Time {
    fn wait(&self, duration: Duration) -> PortFuture<'_, ()> {
        self.clock.advance(duration);
        *self.waited.lock().unwrap() += duration;
        Box::pin(ready(()))
    }
}
