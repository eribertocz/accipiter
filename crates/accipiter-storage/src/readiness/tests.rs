use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use accipiter_ports::{ConditionalWrite, ObjectEntry, StoreError, StoredObject, Version};

use super::*;

/// A store that answers every read with no object, or is down; it counts the writes.
#[derive(Default)]
struct Store {
    down: AtomicBool,
    writes: AtomicUsize,
}

impl Store {
    fn answer<T>(&self, value: T) -> Result<T, StoreError> {
        if self.down.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(value)
        }
    }
}

impl ObjectStore for &Store {
    fn create(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        self.writes.fetch_add(1, Ordering::SeqCst);
        ready(Err(StoreError::Unavailable))
    }

    fn update(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        self.writes.fetch_add(1, Ordering::SeqCst);
        ready(Err(StoreError::Unavailable))
    }

    fn read(
        &self,
        _key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        ready(self.answer(None))
    }

    fn list(
        &self,
        _prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        ready(self.answer(Vec::new()))
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn api_9_2_the_durable_place_is_available_while_it_answers_reads() {
    let store = Store::default();
    let readiness = StoreReadiness::new(&store);
    assert!(block_on(readiness.is_available()));
    store.down.store(true, Ordering::SeqCst);
    assert!(!block_on(readiness.is_available()));
    store.down.store(false, Ordering::SeqCst);
    assert!(block_on(readiness.is_available()));
    assert_eq!(store.writes.load(Ordering::SeqCst), 0);
}
