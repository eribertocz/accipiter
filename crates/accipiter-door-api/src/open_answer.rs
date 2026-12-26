//! What a connection knows of each answer it did not end yet (LIM-7.3).

use std::sync::Arc;

use accipiter_core::{MonotonicInstant, RequestPlace};
use tokio::sync::watch;

/// The answer to one request, from its headers.
#[derive(Default)]
pub(crate) struct Answer {
    /// Whether it was handed over whole, and its last bytes are still to be written.
    pub(crate) unwritten: bool,
    /// Since when its last frame waits for the client, over HTTP/2.
    pub(crate) waiting_since: Option<MonotonicInstant>,
    /// Whether its client took nothing of it for too long.
    pub(crate) slow: bool,
    /// Who is told so.
    pub(crate) told: Option<SlowClient>,
    /// Its place among the requests in progress, given back with it (LIM-10.1).
    pub(crate) place: Option<Arc<RequestPlace>>,
}

impl Answer {
    /// Tells that the client takes nothing.
    pub(crate) fn tell(&mut self) {
        self.slow = true;
        if let Some(told) = &self.told {
            told.0.send_replace(true);
        }
    }
}

/// What tells the delivery of an answer that its client takes no data (LIM-7.3); kept in the
/// response until the connection takes it.
#[derive(Clone, Default)]
pub(crate) struct SlowClient(Arc<watch::Sender<bool>>);

impl SlowClient {
    /// Whether it was told.
    pub(crate) fn is_told(&self) -> bool {
        *self.0.borrow()
    }

    /// Ends once it is told.
    pub(crate) async fn told(&self) {
        // The sender lives as long as `self`.
        let _ = self.0.subscribe().wait_for(|told| *told).await;
    }
}
