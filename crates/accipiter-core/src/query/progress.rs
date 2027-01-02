//! The status of one request as it runs, written to the durable store at each change of stage
//! and at most every second while data flows, so that any replica answers for it (API-6.1).
//!
//! The status only informs: when the store does not take a write, the request goes on, and the
//! next write carries the whole status again.

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{
    Clock, Identity, MonotonicInstant, RequestOutcome, RequestOwner, RequestState, RequestStatus,
    RequestStatuses,
};
use tokio::task::JoinHandle;

use super::DataComponents;

/// The shortest time between two writes of the progress of a request: 1 second **[Default]**
/// (API-6.1).
const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);

/// The status of one request, and when it was last written.
pub(super) struct Progress {
    statuses: Arc<dyn RequestStatuses>,
    clock: Arc<dyn Clock>,
    owner: RequestOwner,
    status: RequestStatus,
    written_at: Option<MonotonicInstant>,
    /// The write in progress of a request that waits for its turn. It is never abandoned half
    /// done: the next write waits for its end, so that the statuses keep their order.
    pending: Option<JoinHandle<()>>,
}

impl Progress {
    /// The status of the request `request_id` of `identity`, not yet written.
    pub(super) fn new(
        components: &DataComponents,
        request_id: RequestId,
        identity: &Identity,
    ) -> Self {
        Self::of_owner(components, request_id, RequestOwner::of(identity))
    }

    /// As [`Progress::new`], for the request of `owner`.
    pub(super) fn of_owner(
        components: &DataComponents,
        request_id: RequestId,
        owner: RequestOwner,
    ) -> Self {
        Self::over(
            Arc::clone(&components.statuses),
            Arc::clone(&components.clock),
            request_id,
            owner,
        )
    }

    fn over(
        statuses: Arc<dyn RequestStatuses>,
        clock: Arc<dyn Clock>,
        request_id: RequestId,
        owner: RequestOwner,
    ) -> Self {
        Self {
            statuses,
            clock,
            owner,
            status: RequestStatus {
                request_id,
                state: RequestState::Running,
                rows_sent: 0,
                bytes_sent: 0,
            },
            written_at: None,
            pending: None,
        }
    }

    /// Writes that the request `request_id` of `owner` waits for its run, a job in the queue.
    pub(super) async fn wait_in_queue(
        components: &DataComponents,
        request_id: RequestId,
        owner: RequestOwner,
    ) {
        let mut progress = Self::of_owner(components, request_id, owner);
        progress.queued(1);
        progress.written().await;
    }

    /// Writes that the request runs, unless it is what was last written.
    pub(super) async fn running(&mut self) {
        self.stage(RequestState::Running).await;
    }

    /// Begins to write that the request waits for its turn at `position` (LIM-11.2), unless it is
    /// what was last written or a write is still in progress. [`Progress::written`] goes on with
    /// it.
    pub(super) fn queued(&mut self, position: u64) {
        let state = RequestState::Queued { position };
        if self.pending.is_some() || self.status.state == state {
            return;
        }
        self.status.state = state;
        let statuses = Arc::clone(&self.statuses);
        let (owner, status) = (self.owner.clone(), self.status.clone());
        self.pending = Some(tokio::spawn(async move {
            let _ = statuses.write(&owner, &status).await;
        }));
    }

    /// Goes on with the write that [`Progress::queued`] began, until its end. It can be dropped
    /// before, and called again.
    pub(super) async fn written(&mut self) {
        if let Some(pending) = &mut self.pending {
            let _ = pending.await;
            self.pending = None;
            self.written_at = Some(self.clock.now_monotonic());
        }
    }

    async fn stage(&mut self, state: RequestState) {
        if self.written_at.is_none() || self.status.state != state {
            self.status.state = state;
            self.write().await;
        }
    }

    /// Takes the `rows` and the `bytes` delivered so far, and writes them if the last write is
    /// at least a second old.
    pub(super) async fn delivered(&mut self, rows: u64, bytes: u64) {
        if (rows, bytes) == (self.status.rows_sent, self.status.bytes_sent) {
            return;
        }
        self.status.rows_sent = rows;
        self.status.bytes_sent = bytes;
        let now = self.clock.now_monotonic();
        let due = self
            .written_at
            .is_none_or(|written| now.duration_since(written) >= PROGRESS_INTERVAL);
        if due {
            self.write().await;
        }
    }

    /// Writes that the request ended now with `outcome`.
    pub(super) async fn end(&mut self, outcome: RequestOutcome) {
        self.status.state = RequestState::Ended {
            outcome,
            at: self.clock.now_utc(),
        };
        self.write().await;
    }

    async fn write(&mut self) {
        self.written().await;
        let _ = self.statuses.write(&self.owner, &self.status).await;
        self.written_at = Some(self.clock.now_monotonic());
    }
}

#[cfg(test)]
mod tests;
