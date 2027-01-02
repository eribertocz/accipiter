//! A store of jobs that freezes the replica that writes to it (JOB-2.3a).

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_core::interfaces::{
    FoundJob, JobRecord, JobRequest, JobStore, PortFuture, StoreError, Version,
};
use accipiter_ports::UtcTimestamp;
use tokio::sync::watch;

/// The store of the jobs of a replica that a case freezes: from its first part until it thaws,
/// nothing that the replica writes reaches the work place.
pub(super) struct Freezing {
    store: Arc<dyn JobStore>,
    frozen: watch::Sender<Option<bool>>,
}

impl Freezing {
    /// A store over `store` that freezes its replica with its first part.
    pub(super) fn new(store: Arc<dyn JobStore>) -> Self {
        Self {
            store,
            frozen: watch::Sender::new(None),
        }
    }

    /// Lets the replica go on, for good.
    pub(super) fn thaw(&self) {
        self.frozen.send_replace(Some(false));
    }

    /// Waits while the replica is frozen.
    async fn thawed(&self) {
        let mut frozen = self.frozen.subscribe();
        let _ = frozen.wait_for(|frozen| *frozen != Some(true)).await;
    }

    /// Waits until the replica froze.
    pub(super) async fn froze(&self) {
        let mut frozen = self.frozen.subscribe();
        let _ = frozen.wait_for(Option::is_some).await;
    }
}

impl JobStore for Freezing {
    fn create<'a>(
        &'a self,
        record: &'a JobRecord,
        request: Option<&'a JobRequest>,
    ) -> PortFuture<'a, Result<Version, StoreError>> {
        self.store.create(record, request)
    }

    fn list(&self) -> PortFuture<'_, Result<Vec<RequestId>, StoreError>> {
        self.store.list()
    }

    fn find(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<FoundJob>, StoreError>> {
        self.store.find(job_id)
    }

    fn request(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<JobRequest>, StoreError>> {
        self.store.request(job_id)
    }

    fn update<'a>(
        &'a self,
        record: &'a JobRecord,
        expected: &'a Version,
    ) -> PortFuture<'a, Result<Option<Version>, StoreError>> {
        Box::pin(async {
            self.thawed().await;
            self.store.update(record, expected).await
        })
    }

    fn write_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
        part: Vec<u8>,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.frozen.send_if_modified(|frozen| {
                let is_first = frozen.is_none();
                *frozen = frozen.or(Some(true));
                is_first
            });
            self.thawed().await;
            self.store.write_part(job_id, run, number, part).await
        })
    }

    fn read_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
    ) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        self.store.read_part(job_id, run, number)
    }

    fn remove_result(&self, job_id: RequestId, run: u32) -> PortFuture<'_, Result<(), StoreError>> {
        self.store.remove_result(job_id, run)
    }

    fn remove(&self, job_id: RequestId) -> PortFuture<'_, Result<(), StoreError>> {
        self.store.remove(job_id)
    }

    fn remove_strays<'a>(
        &'a self,
        known: &'a BTreeSet<RequestId>,
        before: UtcTimestamp,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        self.store.remove_strays(known, before)
    }
}
