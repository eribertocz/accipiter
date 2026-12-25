//! The statuses of the requests of a test door and their cancellation marks, in memory.

use std::collections::BTreeMap;
use std::sync::Mutex;

use accipiter_contracts::RequestId;
use accipiter_core::RequestStatus;
use accipiter_core::interfaces::{
    CancelledBy, FoundStatus, Ownership, PortFuture, RequestOwner, RequestStatuses, StoreError,
};

/// The statuses of the requests and their cancellation marks, in memory.
#[derive(Default)]
pub struct MemoryStatuses {
    pub statuses: Mutex<BTreeMap<RequestId, (RequestOwner, RequestStatus)>>,
    pub marks: Mutex<BTreeMap<RequestId, CancelledBy>>,
}

impl MemoryStatuses {
    /// The identifier of a request that runs, if any.
    pub fn running(&self) -> Option<RequestId> {
        self.statuses
            .lock()
            .unwrap()
            .values()
            .find(|(_, status)| status.state.name() == "running")
            .map(|(_, status)| status.request_id)
    }
}

impl RequestStatuses for MemoryStatuses {
    fn write<'a>(
        &'a self,
        owner: &'a RequestOwner,
        status: &'a RequestStatus,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        let entry = (owner.clone(), status.clone());
        self.statuses
            .lock()
            .unwrap()
            .insert(status.request_id, entry);
        Box::pin(async { Ok(()) })
    }

    fn read<'a>(
        &'a self,
        request_id: RequestId,
        reader: &'a RequestOwner,
    ) -> PortFuture<'a, Result<Option<FoundStatus>, StoreError>> {
        let found = self
            .statuses
            .lock()
            .unwrap()
            .get(&request_id)
            .map(|(owner, status)| FoundStatus {
                status: status.clone(),
                ownership: if owner == reader {
                    Ownership::Owner
                } else {
                    Ownership::Other
                },
            });
        Box::pin(async move { Ok(found) })
    }

    fn mark_cancelled(
        &self,
        request_id: RequestId,
        by: CancelledBy,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        self.marks.lock().unwrap().entry(request_id).or_insert(by);
        Box::pin(async { Ok(()) })
    }

    fn cancellation_mark(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<CancelledBy>, StoreError>> {
        let mark = self.marks.lock().unwrap().get(&request_id).copied();
        Box::pin(async move { Ok(mark) })
    }
}
