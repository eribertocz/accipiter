//! The durable place in memory and a clock whose waits the test ends (CFS-3.11).

use std::collections::BTreeMap;
use std::future::{Future, poll_fn, ready};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Duration;

use accipiter_ports::{
    AuditWait, Clock, ConditionalWrite, MonotonicInstant, ObjectEntry, ObjectKey, ObjectStore,
    PortFuture, StoreError, StoredObject, TestClock, UtcTimestamp, Version,
};

/// 2027-01-15T08:00:00Z.
pub const START: i128 = 1_800_000_000_000_000_000;

/// The objects of the place, each with its version, and the count of writes.
type Objects = (BTreeMap<ObjectKey, (Vec<u8>, Version)>, u64);

/// The durable place in memory; a version is the number of the write that made it.
#[derive(Clone, Default)]
pub struct Memory(Arc<Mutex<Objects>>);

impl Memory {
    /// The content at `key`.
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let objects = self.0.lock().unwrap();
        objects
            .0
            .get(&ObjectKey::new(key).unwrap())
            .map(|(bytes, _)| bytes.clone())
    }

    fn write(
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
        ready(Ok(objects.0.get(key).map(|(bytes, version)| {
            StoredObject {
                bytes: bytes.clone(),
                version: version.clone(),
            }
        })))
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        let objects = self.0.lock().unwrap();
        ready(Ok(objects
            .0
            .iter()
            .filter(|(key, _)| prefix.is_none_or(|prefix| key.is_under(prefix)))
            .map(|(key, (bytes, _))| ObjectEntry {
                key: key.clone(),
                size: bytes.len() as u64,
            })
            .collect()))
    }
}

/// Whether a wait is over, and who to wake when it is.
#[derive(Default)]
struct Alarm {
    rung: bool,
    waker: Option<Waker>,
}

/// The test clock and the waits in progress, by their deadline since the start.
struct Inner {
    clock: TestClock,
    waits: Mutex<Vec<(Duration, Arc<Mutex<Alarm>>)>>,
}

/// A clock and its waits, which move only when the test moves them.
#[derive(Clone)]
pub struct Time(Arc<Inner>);

impl Time {
    pub fn new() -> Self {
        Self(Arc::new(Inner {
            clock: TestClock::new(UtcTimestamp::from_unix_nanoseconds(START)),
            waits: Mutex::new(Vec::new()),
        }))
    }

    /// The time since the start.
    pub fn elapsed(&self) -> Duration {
        self.0.clock.now_monotonic().since_origin()
    }

    /// The earliest deadline of the waits in progress.
    pub fn next_deadline(&self) -> Option<Duration> {
        let waits = self.0.waits.lock().unwrap();
        waits
            .iter()
            .filter(|(_, alarm)| Arc::strong_count(alarm) > 1)
            .map(|(deadline, _)| *deadline)
            .min()
    }

    /// Moves the clock to the earliest deadline and ends the waits that reach it.
    pub fn advance_to_next(&self) {
        let deadline = self.next_deadline().unwrap();
        self.0
            .clock
            .advance(deadline.saturating_sub(self.elapsed()));
        let mut waits = self.0.waits.lock().unwrap();
        let (due, pending): (Vec<_>, Vec<_>) = waits.drain(..).partition(|(at, _)| *at <= deadline);
        *waits = pending;
        drop(waits);
        for (_, alarm) in due {
            let waker = {
                let mut alarm = alarm.lock().unwrap();
                alarm.rung = true;
                alarm.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
}

impl Clock for Time {
    fn now_utc(&self) -> UtcTimestamp {
        self.0.clock.now_utc()
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.0.clock.now_monotonic()
    }
}

impl AuditWait for Time {
    fn wait(&self, duration: Duration) -> PortFuture<'_, ()> {
        let alarm = Arc::new(Mutex::new(Alarm {
            rung: duration.is_zero(),
            waker: None,
        }));
        if !duration.is_zero() {
            let deadline = self.elapsed() + duration;
            self.0
                .waits
                .lock()
                .unwrap()
                .push((deadline, Arc::clone(&alarm)));
        }
        Box::pin(poll_fn(move |context| {
            let mut alarm = alarm.lock().unwrap();
            if alarm.rung {
                return Poll::Ready(());
            }
            alarm.waker = Some(context.waker().clone());
            Poll::Pending
        }))
    }
}
