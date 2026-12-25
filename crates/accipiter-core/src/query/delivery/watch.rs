//! The watch over the cancellation mark of a running request: the replica that runs it reads
//! the mark at least every second, wherever the mark was written, and withdraws the request
//! (API-6.2).

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_ports::RequestStatuses;
use tokio::task::JoinHandle;

use super::super::withdrawal::Withdrawal;

/// How often the mark is read: every second **[Default]** (API-6.2).
const MARK_INTERVAL: Duration = Duration::from_secs(1);

/// The watch of one request, which stops when it is dropped.
pub(super) struct MarkWatch {
    task: JoinHandle<()>,
}

impl MarkWatch {
    /// Watches the mark of `request_id` in `statuses`; once it is there, the
    /// request withdraws in the name of who wrote it.
    pub(super) fn start(
        statuses: Arc<dyn RequestStatuses>,
        request_id: RequestId,
        withdrawal: Withdrawal,
    ) -> Self {
        let task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(MARK_INTERVAL).await;
                if let Ok(Some(marked_by)) = statuses.cancellation_mark(request_id).await {
                    withdrawal.withdraw(marked_by);
                    return;
                }
            }
        });
        Self { task }
    }

    /// Stops reading the mark: the execution ended.
    pub(super) fn stop(&self) {
        self.task.abort();
    }
}

impl Drop for MarkWatch {
    fn drop(&mut self) {
        self.task.abort();
    }
}
