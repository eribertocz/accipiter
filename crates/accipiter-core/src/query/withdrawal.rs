//! The withdrawal of one request: its client went away or takes nothing, or its cancellation mark
//! was read (REC-12.1, API-6.2, LIM-7.3). It ends the request, and its execution only when no
//! other shares it (REC-9.3).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::CancelledBy;
use tokio::sync::watch;

/// Why the door drops a request that runs, shared by every part of the request (LIM-7.3): its
/// client went away, unless the door says that it takes no data.
#[derive(Debug, Clone, Default)]
pub struct DroppedRequest(Arc<AtomicBool>);

impl DroppedRequest {
    /// Tells that the client of the request takes no data, before the door drops the request: it
    /// ends with `ACC_LIM_SLOW_CLIENT`, cancelled by `limit`.
    pub fn for_slow_client(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Who cancels the request that is dropped now.
    pub(super) fn by(&self) -> CancelledBy {
        if self.0.load(Ordering::Acquire) {
            CancelledBy::Limit
        } else {
            CancelledBy::Client
        }
    }
}

/// The code of a request cancelled by `by`: `ACC_LIM_SLOW_CLIENT` when a limit did it (LIM-7.3)
/// and `ACC_REC_CANCELLED` otherwise (REC-12.2).
pub(super) const fn cancellation_code(by: CancelledBy) -> ErrorCode {
    match by {
        CancelledBy::Limit => ErrorCode::LimSlowClient,
        CancelledBy::Client | CancelledBy::Operator => ErrorCode::RecCancelled,
    }
}

/// Why one request ends before its result does.
#[derive(Debug, Clone, Copy)]
enum Cause {
    /// Somebody cancelled it.
    Cancelled(CancelledBy),
    /// Its result, that of a job, cannot be kept: it fails with this code.
    Failed(ErrorCode),
}

/// Who withdrew one request, shared by those who can withdraw it and by its delivery.
#[derive(Debug, Clone)]
pub(super) struct Withdrawal(Arc<watch::Sender<Option<Cause>>>);

impl Default for Withdrawal {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(None)))
    }
}

impl Withdrawal {
    /// Withdraws the request in the name of `by`, unless it withdrew already.
    pub(super) fn withdraw(&self, by: CancelledBy) {
        self.settle(Cause::Cancelled(by));
    }

    /// Ends the request as failed with `code`, unless it withdrew already.
    pub(super) fn fail(&self, code: ErrorCode) {
        self.settle(Cause::Failed(code));
    }

    fn settle(&self, cause: Cause) {
        self.0.send_if_modified(|settled| {
            let first = settled.is_none();
            settled.get_or_insert(cause);
            first
        });
    }

    /// Waits until the request withdraws.
    pub(super) async fn withdrawn(&self) {
        // The sender lives as long as `self`, so the wait ends only with the withdrawal.
        let _ = self.0.subscribe().wait_for(Option::is_some).await;
    }

    /// Who withdrew the request: its client, unless another did it first.
    pub(super) fn by(&self) -> CancelledBy {
        match *self.0.borrow() {
            Some(Cause::Cancelled(by)) => by,
            Some(Cause::Failed(_)) | None => CancelledBy::Client,
        }
    }

    /// The code the request fails with, when nobody cancelled it.
    pub(super) fn failure(&self) -> Option<ErrorCode> {
        match *self.0.borrow() {
            Some(Cause::Failed(code)) => Some(code),
            Some(Cause::Cancelled(_)) | None => None,
        }
    }
}
