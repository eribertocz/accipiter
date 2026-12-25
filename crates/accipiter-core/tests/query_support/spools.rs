//! The spools of the tests, in memory: what was opened, written and deleted, and their failures.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use accipiter_ports::{Spool, Spools, StoreError};

/// Spools that keep their parts in memory.
#[derive(Default)]
pub struct TestSpools {
    pub opened: AtomicUsize,
    pub written: AtomicUsize,
    pub deleted: Arc<AtomicUsize>,
    /// The failure of every write once this many parts were written.
    pub failure: Mutex<Option<(usize, StoreError)>>,
}

/// One spool of [`TestSpools`].
struct TestSpool {
    spools: Arc<TestSpools>,
    parts: VecDeque<Vec<u8>>,
}

/// The [`Spools`] of the shared [`TestSpools`].
pub struct SharedSpools(pub Arc<TestSpools>);

impl Spools for SharedSpools {
    fn open(&self) -> Result<Box<dyn Spool>, StoreError> {
        self.0.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(TestSpool {
            spools: Arc::clone(&self.0),
            parts: VecDeque::new(),
        }))
    }
}

impl Spool for TestSpool {
    fn write(&mut self, part: Vec<u8>) -> Result<(), StoreError> {
        let written = self.spools.written.fetch_add(1, Ordering::SeqCst);
        if let Some((parts, failure)) = *self.spools.failure.lock().unwrap()
            && written >= parts
        {
            return Err(failure);
        }
        self.parts.push_back(part);
        Ok(())
    }

    fn read(&mut self) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.parts.pop_front())
    }
}

impl Drop for TestSpool {
    fn drop(&mut self) {
        self.spools.deleted.fetch_add(1, Ordering::SeqCst);
    }
}
