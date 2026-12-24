//! The watch over the cancellation mark of a running request: the replica that runs it reads
//! the mark at least every second, wherever the mark was written, and withdraws the request
//! (API-6.2).

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::{CancelledBy, RequestStatuses};
use tokio::task::JoinHandle;

use super::super::withdrawal::Withdrawal;

/// How often the mark is read: every second **[Default]** (API-6.2).
const MARK_INTERVAL: Duration = Duration::from_secs(1);

/// The watch of one request, which stops when it is dropped.
pub(super) struct MarkWatch {
    task: JoinHandle<()>,
    by: Arc<OnceLock<CancelledBy>>,
}

impl MarkWatch {
    /// Watches the mark of `request_id` in `statuses`; once it is there, the
    /// request withdraws.
    pub(super) fn start(
        statuses: Arc<dyn RequestStatuses>,
        request_id: RequestId,
        withdrawal: Withdrawal,
    ) -> Self {
        let by = Arc::new(OnceLock::new());
        let seen = Arc::clone(&by);
        let task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(MARK_INTERVAL).await;
                if let Ok(Some(marked_by)) = statuses.cancellation_mark(request_id).await {
                    let _ = seen.set(marked_by);
                    withdrawal.withdraw();
                    return;
                }
            }
        });
        Self { task, by }
    }

    /// Stops reading the mark: the execution ended.
    pub(super) fn stop(&self) {
        self.task.abort();
    }

    /// Who marked the request as cancelled, if its mark was read.
    pub(super) fn marked_by(&self) -> Option<CancelledBy> {
        self.by.get().copied()
    }
}

impl Drop for MarkWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}
