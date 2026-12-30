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

/// Who withdrew one request, shared by those who can withdraw it and by its delivery.
#[derive(Debug, Clone)]
pub(super) struct Withdrawal(Arc<watch::Sender<Option<CancelledBy>>>);

impl Default for Withdrawal {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(None)))
    }
}

impl Withdrawal {
    /// Withdraws the request in the name of `by`, unless it withdrew already.
    pub(super) fn withdraw(&self, by: CancelledBy) {
        self.0.send_if_modified(|withdrawn| {
            let first = withdrawn.is_none();
            withdrawn.get_or_insert(by);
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
        self.0.borrow().unwrap_or(CancelledBy::Client)
    }
}
