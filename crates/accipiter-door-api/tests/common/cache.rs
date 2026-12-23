//! The administration of a cache that keeps the ranges it purged (CCH-10).

use std::sync::Mutex;

use accipiter_core::interfaces::{
    CacheAdministration, CachePartition, CacheUsage, MemoryUsage, PortFuture, PurgeFailure,
    PurgeRange, Purged,
};

/// A cache that is on once a test says so.
#[derive(Default)]
pub struct TestCache {
    pub on: Mutex<bool>,
    pub failure: Mutex<Option<PurgeFailure>>,
    pub purges: Mutex<Vec<PurgeRange>>,
}

impl CacheAdministration for TestCache {
    fn usage(&self) -> Option<CacheUsage> {
        let last_mark = u64::try_from(self.purges.lock().unwrap().len()).ok();
        self.on.lock().unwrap().then(|| CacheUsage {
            partition: Some(CachePartition {
                dialect: "TEST".to_owned(),
                engine_version: "1.0.0".to_owned(),
            }),
            memory: MemoryUsage {
                entries: 1_200,
                bytes: 734_003_200,
                max_bytes: 2_147_483_648,
            },
            last_mark,
        })
    }

    fn purge<'a>(&'a self, range: &'a PurgeRange) -> PortFuture<'a, Result<Purged, PurgeFailure>> {
        if let Some(failure) = *self.failure.lock().unwrap() {
            return Box::pin(std::future::ready(Err(failure)));
        }
        let mut purges = self.purges.lock().unwrap();
        purges.push(range.clone());
        let answer = Purged {
            mark: u64::try_from(purges.len()).unwrap(),
            range: range.clone(),
            removed_here: 12,
            effective_everywhere_in_seconds: 60,
        };
        Box::pin(std::future::ready(Ok(answer)))
    }
}
