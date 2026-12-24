//! The withdrawal of one request: its client went away, or its cancellation mark was read
//! (REC-12.1, API-6.2). It ends the request, and its execution only when no other shares it
//! (REC-9.3).

use std::sync::Arc;

use tokio::sync::watch;

/// Whether one request withdrew, shared by those who can withdraw it and by its delivery.
#[derive(Debug, Clone)]
pub(super) struct Withdrawal(Arc<watch::Sender<bool>>);

impl Default for Withdrawal {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }
}

impl Withdrawal {
    /// Withdraws the request.
    pub(super) fn withdraw(&self) {
        self.0.send_replace(true);
    }

    /// Waits until the request withdraws.
    pub(super) async fn withdrawn(&self) {
        // The sender lives as long as `self`, so the wait ends only with the withdrawal.
        let _ = self.0.subscribe().wait_for(|withdrawn| *withdrawn).await;
    }
}
